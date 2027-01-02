//! Materialize checked semantic values at JVM consumption boundaries.
//!
//! Common IR has already selected the callable, argument mapping, and semantic types. This module
//! owns only the physical JVM transition applied immediately after an operand is emitted: scalar
//! boxing/unboxing, value-class carriers, numeric conversion, and reference stack coercion.

use super::*;

/// An operand whose value arrives in an erased reference slot before checked IR narrows it.
pub(super) enum ErasedResult {
    /// A call's erased result under the implicit coercion to its substituted type.
    Coerced { call: krusty::ir::ExprId, slot: Ty },
    /// A function value's `invoke`, whose result is `Object`.
    Invocation,
    /// A suspension point's erased `Object` result, which kotlinc coerces only for a consumer
    /// that needs a narrower type (see [`Emitter::erased_suspension_point`]).
    Suspension,
    /// A same-module inline suspend function's expansion that yields a suspension point's result:
    /// the callee's JVM result is `Object`, so kotlinc's inliner hands that erased result to the
    /// consumer, which narrows it only if it needs a narrower type. `result` is the copied body's
    /// coercion of the point to the callee's declared result.
    CopiedSuspension { result: krusty::ir::ExprId },
    /// A block whose statements run for effect before its value, a suspension point's erased
    /// result (a lambda body `{ val x = f(); suspending(x) }`): kotlinc's block leaves that
    /// result on the stack as it is, and its consumer narrows it only if it needs a narrower type.
    BlockSuspension { tail: krusty::ir::ExprId },
    /// A block of no statements whose value is a generic call's erased result under its coercion
    /// (a lambda body `{ id(x) }`): kotlinc's block yields that value unmaterialized, so the
    /// block's consumer narrows it. `result` is the block's value and `inner` how that value
    /// reaches the consumer erased.
    BlockValue {
        result: krusty::ir::ExprId,
        inner: ErasedBlockValue,
    },
    /// A mutable captured variable read from `Ref$ObjectRef.element`, whose JVM slot is
    /// `Ljava/lang/Object;`. Consumers materialize it at their own type rather than eagerly
    /// narrowing it at every `getfield`.
    SharedCell {
        holder: krusty::ir::ExprId,
        elem: Ty,
    },
    /// A null assertion directly over a shared cell read, leaving the checked `Ref$ObjectRef.element`
    /// in its `Ljava/lang/Object;` slot so consumers narrow it once to their own target.
    SharedCellAssertion,
    /// A virtual call or property read whose fake-override realization widens its return slot.
    OverriddenCall { key: krusty::ir::ExprId, slot: Ty },
}

/// The erased classification a block propagates from its value.
pub(super) enum ErasedBlockValue {
    /// The value is a call's erased result under its coercion; `slot` is the call's.
    Coerced { slot: Ty },
    /// The value is a function value's `invoke`, whose result is `Object`.
    Invocation,
    /// The value is an overridden call whose realization widens its return slot.
    OverriddenCall { key: krusty::ir::ExprId, slot: Ty },
}

/// How a reference value reaches a consumer's reference type.
pub(super) enum ReferenceCoercion {
    /// The value is already acceptable; the verifier keeps its current type.
    Unchanged,
    /// A `checkcast` to this internal name.
    Cast(String),
    /// A value-class or unsigned carrier, adapted by `narrow_on_stack`.
    Carried,
}

impl Emitter<'_> {
    /// Materialize an assignment value at the slot's consumption boundary. The flag says
    /// that a FunctionN invocation already fills an erased target slot and needs no adaptation.
    pub(super) fn emit_assignment_operand(
        &mut self,
        value: ExprId,
        jt: Ty,
        code: &mut CodeBuilder,
    ) -> (Ty, bool) {
        // An erased `FunctionN.invoke` stored into an `Object` slot stays `Object`.
        // The consumer after the store narrows it; casting at the store would put
        // the checkcast inside the protected range.
        // `FunctionN.invoke` returns `Object` even when the function type says
        // `Unit`. A `Unit` consumer pops that object; an `Object` slot stores it.
        let keep_erased_invoke = jvm_is_erased_top(jt)
            && matches!(
                self.ir.expr(value),
                IrExpr::InvokeFunction { ret, .. } if *ret != Ty::Nothing
            );
        if keep_erased_invoke {
            self.erased_results.insert(value);
        }
        // Any other value reaches the slot as a declaration's initializer does,
        // in the slot an erased result leaves.
        let source = if keep_erased_invoke {
            self.emit_value(value, code);
            self.erased_results.remove(&value);
            self.value_ty(value)
        } else if let Some(boxed) = self
            .smart_cast_box_read(value)
            .filter(|_| ir_ty_to_jvm(&jt).is_reference())
        {
            self.emit_consumed_operand(boxed, code)
        } else if let Some(operand) = (jt.is_reference()
            && !krusty::jvm::names::same_type_descriptor(self.value_ty(value), jt))
        .then(|| self.uncast_for_declared_consumer(value))
        .flatten()
        {
            // A smart cast is kotlinc's implicit cast, which the slot materializes at its own
            // declared type.
            self.emit_consumed_operand(operand, code)
        } else {
            self.emit_consumed_operand(value, code)
        };
        (source, keep_erased_invoke)
    }

    /// Read a boxed mutable local at either its declared value type or its holder field type.
    ///
    /// Ordinary consumers need the `ObjectRef.element` value narrowed to the checked reference
    /// type. A reference comparison accepts the `Object` slot directly, exactly as `if_acmp*` does,
    /// and must not introduce a checkcast that cannot affect reference identity.
    pub(super) fn emit_shared_cell_read(
        &mut self,
        holder: krusty::ir::ExprId,
        elem: Ty,
        materialize: bool,
        code: &mut CodeBuilder,
    ) -> Ty {
        self.emit_value(holder, code);
        let (class, descriptor) = ref_class(&elem);
        let field = self.cw.fieldref(class, "element", descriptor);
        let slot = krusty::jvm::physical_type::descriptor_operand_ty(descriptor);
        code.getfield(field, slot_words(slot) as i32);
        if materialize {
            self.narrow_shared_cell_element(elem, code)
        } else {
            slot
        }
    }

    /// Narrow a shared cell's `element`, read in its holder field's slot, to the checked element
    /// type, answering the resulting stack type.
    pub(super) fn narrow_shared_cell_element(&mut self, elem: Ty, code: &mut CodeBuilder) -> Ty {
        let value = ir_ty_to_jvm(&elem);
        if value.is_reference()
            && krusty::jvm::names::instanceof_internal_name(value) != "java/lang/Object"
        {
            let target = self
                .cw
                .class_ref(&krusty::jvm::names::instanceof_internal_name(value));
            code.checkcast(target);
        }
        value
    }

    /// Whether the consumer of `expression`, which converts it to `expected`, narrows the value
    /// from the erased slot the call leaves instead of from the type the call is read at.
    pub(super) fn consumer_narrows_erased_result(
        &self,
        expression: krusty::ir::ExprId,
        expected: Ty,
    ) -> bool {
        matches!(
            self.erased_reference_result(expression),
            Some(
                ErasedResult::Invocation
                    | ErasedResult::Suspension
                    | ErasedResult::CopiedSuspension { .. }
                    | ErasedResult::BlockSuspension { .. }
                    | ErasedResult::SharedCell { .. }
                    | ErasedResult::SharedCellAssertion
                    | ErasedResult::OverriddenCall { .. }
            )
        ) || matches!(
            self.erased_reference_result(expression),
            Some(ErasedResult::Coerced { call, slot })
                if !jvm_is_erased_top(ir_ty_to_jvm(&slot))
                    || self.retains_declaration_result_slot(expression, call, slot)
        ) || matches!(
            self.erased_reference_result(expression),
            Some(ErasedResult::BlockValue {
                inner: ErasedBlockValue::Invocation | ErasedBlockValue::OverriddenCall { .. },
                ..
            })
        ) || matches!(
            self.erased_reference_result(expression),
            Some(ErasedResult::BlockValue {
                inner: ErasedBlockValue::Coerced { slot },
                ..
            }) if jvm_is_erased_top(ir_ty_to_jvm(&slot)) && ir_ty_to_jvm(&expected).is_reference()
        )
    }

    /// Emit `expression` and materialize it at the consumer's declared type.
    pub(super) fn emit_value_as(
        &mut self,
        expression: krusty::ir::ExprId,
        expected: Ty,
        code: &mut CodeBuilder,
    ) {
        // A checked implicit coercion can name the call-site substitution even though the value
        // still occupies the declaration's erased bound. Let this consumer choose whether that
        // bound needs narrowing; eagerly emitting the coercion can cast `Comparable` to `String`
        // and then back to `Comparable` for a function that returns the bound itself.
        if let Some(boxed) = self
            .smart_cast_box_read(expression)
            .filter(|_| ir_ty_to_jvm(&expected).is_reference())
        {
            let source = self.emit_consumed_operand(boxed, code);
            self.coerce_reference_on_stack(source, expected, code);
            return;
        }
        let mut distributed = false;
        let source = if self.consumer_narrows_erased_result(expression, expected) {
            self.emit_consumed_operand(expression, code)
        } else if let Some(operand) = (ir_ty_to_jvm(&expected).is_reference()
            && !krusty::jvm::names::same_type_descriptor(
                self.value_ty(expression),
                ir_ty_to_jvm(&expected),
            ))
        .then(|| self.uncast_for_declared_consumer(expression))
        .flatten()
        {
            // A smart cast is kotlinc's implicit cast, which its consumer materializes at its own
            // declared type: the value is cast once, to what the consumer needs.
            distributed = self.emit_value_distributing(operand, expected, code);
            self.value_ty(operand)
        } else {
            distributed = self.emit_value_distributing(expression, expected, code);
            self.value_ty(expression)
        };
        let target = ir_ty_to_jvm(&expected);
        if distributed {
            return;
        }
        // A type-parameter local kept in its erased reference slot is read here as the
        // primitive the caller returns. The store boxed into that slot; this is the unbox.
        if source.is_reference() && target.is_jvm_scalar() {
            unbox_prim_from(
                self.cw,
                code,
                source,
                semantic_scalar_adapter(expected, target),
            );
            return;
        }
        self.coerce_reference_on_stack(source, expected, code);
    }

    /// A coercion that only reads a call's physical result as its semantic type: the checked
    /// declaration-result narrowing, or the boundary a dependency call's realization placed over
    /// the provider's erased result.
    /// A null assertion over that result checks the same slot, so the boundary is the same.
    pub(super) fn is_call_result_boundary(&self, coercion: u32, arg: u32) -> bool {
        let checked = self.asserted_value(arg);
        self.ir.declaration_result_coercions.contains(&coercion)
            || (matches!(self.ir.expr(checked), IrExpr::Call { .. })
                && self.ir.physical_type(checked).is_some())
    }

    /// The generic call whose erased reference slot `expression` reads as a scalar.
    pub(super) fn scalar_read_of_erased_call(
        &self,
        expression: krusty::ir::ExprId,
    ) -> Option<krusty::ir::ExprId> {
        match self.ir.expr(expression) {
            krusty::ir::IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if self.is_call_result_boundary(expression, *arg)
                && self
                    .ir
                    .physical_type(*arg)
                    .is_some_and(|slot| ir_ty_to_jvm(&slot).is_reference())
                && !ir_ty_to_jvm(&self.value_ty(expression)).is_reference() =>
            {
                Some(*arg)
            }
            _ => None,
        }
    }

    /// The value beneath every null assertion over `expression`: the slot those checks read.
    fn asserted_value(&self, mut expression: krusty::ir::ExprId) -> krusty::ir::ExprId {
        while let IrExpr::NotNullAssert { operand, .. } = self.ir.expr(expression) {
            expression = *operand;
        }
        expression
    }

    /// Defer only a call-result boundary (the checked declaration-result conversion, or a
    /// dependency realization's) while that call still owns its recorded reference slot. Inline
    /// expansion and suspension-result materialization own their replacement values; ordinary
    /// smart casts are separate checked conversions. A property read owns the slot its value type
    /// names, which is the accessor's result.
    fn retains_declaration_result_slot(
        &self,
        expression: krusty::ir::ExprId,
        producer: krusty::ir::ExprId,
        slot: Ty,
    ) -> bool {
        if !self.is_call_result_boundary(expression, producer)
            || self.transformed_result(producer).is_some()
        {
            return false;
        }
        // A null assertion checks the same slot it reads, so a producer beneath one still owns it.
        let checked = self.asserted_value(producer);
        if matches!(self.ir.expr(checked), IrExpr::PropertyRead { .. }) {
            return self.value_ty(producer) == ir_ty_to_jvm(&slot);
        }
        let recorded = self
            .ir
            .physical_type(producer)
            .or_else(|| self.ir.physical_type(checked));
        if recorded.map(|ty| ir_ty_to_jvm(&ty)) != Some(ir_ty_to_jvm(&slot)) {
            return false;
        }
        let Some(call) = crate::call_result_boundaries::declaration_result_call(self.ir, producer)
        else {
            return false;
        };
        (crate::call_result_boundaries::emits_as_call(self.ir, call)
            || crate::reified_operations::returns_reified_safe_cast(self.ir, call))
            && self.transformed_result(call).is_none()
    }

    /// Emit an operand whose consumer materializes it at its own slot type, answering the stack type
    /// left for that materialization. An erased reference result stays erased here: kotlinc narrows
    /// it only when the consumer's type asks for it, not to the substituted type.
    pub(super) fn emit_consumed_operand(
        &mut self,
        expression: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) -> Ty {
        if matches!(
            self.ir.expr(expression),
            IrExpr::Vararg {
                array_type,
                elements,
                spreads,
                ..
            } if super::vararg::produces_erased_reference_spread(
                self.ir,
                array_type,
                elements,
                spreads,
            )
        ) {
            self.erased_results.insert(expression);
            self.emit_value(expression, code);
            self.erased_results.remove(&expression);
            return Ty::obj_args("kotlin/Array", &[Ty::obj("java/lang/Object")]);
        }
        match self.erased_reference_result(expression) {
            Some(ErasedResult::Coerced { call, slot }) => {
                // A call whose overridden declaration's realization erases its result leaves
                // that slot for this consumer, as kotlinc passes it.
                let realized = self.erased_override_result(call).is_some();
                let inserted = realized && self.erased_results.insert(call);
                self.emit_deferred_coercion(expression, call, code);
                if inserted {
                    self.erased_results.remove(&call);
                }
                slot
            }
            Some(ErasedResult::Suspension) => {
                self.emit_erased_suspension(expression, code);
                Ty::obj("java/lang/Object")
            }
            Some(ErasedResult::CopiedSuspension { result }) => {
                self.erased_results.insert(result);
                self.emit_value(expression, code);
                self.erased_results.remove(&result);
                Ty::obj("java/lang/Object")
            }
            Some(ErasedResult::BlockSuspension { tail }) => {
                self.erased_results.insert(tail);
                self.emit_value(expression, code);
                self.erased_results.remove(&tail);
                Ty::obj("java/lang/Object")
            }
            Some(ErasedResult::BlockValue { result, inner }) => {
                let inserted_key = match inner {
                    ErasedBlockValue::OverriddenCall { key, .. } => key,
                    ErasedBlockValue::Coerced { .. } | ErasedBlockValue::Invocation => result,
                };
                let inserted = self.erased_results.insert(inserted_key);
                self.emit_value(expression, code);
                if inserted {
                    self.erased_results.remove(&inserted_key);
                }
                match inner {
                    ErasedBlockValue::Coerced { slot }
                    | ErasedBlockValue::OverriddenCall { slot, .. } => slot,
                    ErasedBlockValue::Invocation => Ty::obj("java/lang/Object"),
                }
            }
            Some(ErasedResult::SharedCell { holder, elem }) => {
                self.emit_shared_cell_read(holder, elem, false, code)
            }
            Some(ErasedResult::SharedCellAssertion) => {
                let inserted = self.erased_results.insert(expression);
                self.emit_value(expression, code);
                if inserted {
                    self.erased_results.remove(&expression);
                }
                Ty::obj("java/lang/Object")
            }
            Some(ErasedResult::OverriddenCall { key, slot }) => {
                let inserted = self.erased_results.insert(key);
                if key == expression || !matches!(self.ir.expr(key), IrExpr::NotNullAssert { .. }) {
                    self.emit_value(expression, code);
                } else {
                    // The coercion over a checked result is the consumer's to make.
                    self.emit_deferred_coercion(expression, key, code);
                }
                if inserted {
                    self.erased_results.remove(&key);
                }
                slot
            }
            Some(ErasedResult::Invocation) => {
                // Scoped to this one emission: a copy of the node emitted elsewhere (a `finally`
                // body) narrows as usual.
                self.erased_results.insert(expression);
                self.emit_value(expression, code);
                self.erased_results.remove(&expression);
                Ty::obj("java/lang/Object")
            }
            None => {
                self.emit_value(expression, code);
                self.value_ty(expression)
            }
        }
    }

    /// Emit a deferred coercion's producer in the coercion's place. The coercion still owns its
    /// debug lines: the line it starts on, and the end line its evaluated result marks, exactly
    /// as emitting the coercion itself would record them.
    pub(super) fn emit_deferred_coercion(
        &mut self,
        coercion: krusty::ir::ExprId,
        producer: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        self.mark_value_expression_start(coercion, code);
        // The consumer reads the slot an overridden-call realization leaves, so the call itself
        // does not narrow it.
        let leaves_realized_slot =
            self.erased_override_result(producer).is_some() && self.erased_results.insert(producer);
        self.emit_value(producer, code);
        if leaves_realized_slot {
            self.erased_results.remove(&producer);
        }
        if !code.is_dead() && self.operand_lines.omitted_evaluated_result_end != Some(coercion) {
            if let Some(line) = self.ir.evaluated_result_end_line(coercion) {
                self.mark_expression_line(coercion, line, code);
                code.nop();
            }
        }
    }

    /// How `expression` produces a reference value in an erased `Object` slot that checked IR
    /// narrows to another JVM reference type: a generic declaration's result (from a source or provider
    /// callee) under its implicit coercion, or a function value's `invoke`. Carriers (value
    /// classes, unsigned, primitives) keep their own adaptation.
    pub(super) fn erased_reference_result(
        &self,
        expression: krusty::ir::ExprId,
    ) -> Option<ErasedResult> {
        if self.ir.jvm_storage_coercions.contains(&expression) {
            return None;
        }
        let narrows_object = |target: Ty| {
            let jvm = ir_ty_to_jvm(&target);
            jvm.is_reference()
                && krusty::jvm::names::instanceof_internal_name(jvm) != "java/lang/Object"
        };
        let narrows = |slot: Ty, target: Ty| {
            ir_ty_to_jvm(&slot).is_reference()
                && ir_ty_to_jvm(&target).is_reference()
                && matches!(
                    self.reference_coercion(slot, target),
                    ReferenceCoercion::Cast(_)
                )
        };
        // A point's reference result reaches every consumer in the slot the point leaves. A
        // scalar or value-class result is unboxed by the point itself when it closes.
        let value = self.value_ty(expression);
        if ir_ty_to_jvm(&value).is_reference()
            && self
                .erased_suspension_point(expression)
                .and_then(|point| self.transformed_result(point))
                .is_some_and(narrows_object)
        {
            return Some(ErasedResult::Suspension);
        }
        if let Some(result) = self
            .copied_suspension_result(expression)
            .filter(|_| narrows_object(value))
        {
            return Some(ErasedResult::CopiedSuspension { result });
        }
        if let Some(tail) = self
            .erased_block_suspension_tail(expression)
            .filter(|_| narrows_object(value))
        {
            return Some(ErasedResult::BlockSuspension { tail });
        }
        match self.ir.expr(expression) {
            IrExpr::Block {
                value: Some(result),
                stmts,
            } if stmts.is_empty() => match self.erased_reference_result(*result) {
                Some(ErasedResult::Coerced { slot, .. }) => Some(ErasedResult::BlockValue {
                    result: *result,
                    inner: ErasedBlockValue::Coerced { slot },
                }),
                Some(ErasedResult::Invocation) => Some(ErasedResult::BlockValue {
                    result: *result,
                    inner: ErasedBlockValue::Invocation,
                }),
                Some(ErasedResult::OverriddenCall { key, slot }) => {
                    Some(ErasedResult::BlockValue {
                        result: *result,
                        inner: ErasedBlockValue::OverriddenCall { key, slot },
                    })
                }
                _ => None,
            },
            krusty::ir::IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                // `!!` gives its non-null result a coercion of its own over the nullable one, and a
                // non-null value reaching a nullable slot gets one over the non-null one. Over
                // a call-result boundary that keeps one JVM representation, that boundary's erased
                // result is what reaches the consumer. A coercion that unboxes (`Int?` to `int`)
                // or changes a value class's carrier is a representation the consumer needs.
                if let IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg: checked,
                    type_operand: nullable,
                    ..
                } = self.ir.expr(*arg)
                {
                    if ((nullable.is_nullable() && nullable.non_null() == *type_operand)
                        || (type_operand.is_nullable() && type_operand.non_null() == *nullable))
                        && ir_ty_to_jvm(nullable) == ir_ty_to_jvm(type_operand)
                        && self.is_call_result_boundary(*arg, *checked)
                    {
                        return self.erased_reference_result(*arg);
                    }
                }
                // A checked call result stays in the slot its check read.
                if matches!(self.ir.expr(*arg), IrExpr::NotNullAssert { .. }) {
                    if let Some(ErasedResult::OverriddenCall { key, slot }) =
                        self.erased_reference_result(*arg)
                    {
                        return narrows(slot, *type_operand)
                            .then_some(ErasedResult::OverriddenCall { key, slot });
                    }
                }
                // A coercion that keeps the representation of the coercion beneath it (a platform
                // type's view as its non-null form) changes nothing the JVM sees either.
                if let IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    type_operand: beneath,
                    ..
                } = self.ir.expr(*arg)
                {
                    if ir_ty_to_jvm(beneath) == ir_ty_to_jvm(type_operand)
                        && ir_ty_to_jvm(type_operand).is_reference()
                    {
                        if let Some(result) = self.erased_reference_result(*arg) {
                            return Some(result);
                        }
                    }
                }
                // A coercion to `Object` over another coercion (a suspend function's result slot
                // over the body's value) changes nothing the JVM sees: the consumer of the slot
                // is the one that narrows, so the inner coercion's erased result reaches it.
                if jvm_is_erased_top(ir_ty_to_jvm(type_operand)) {
                    let mut inner = *arg;
                    while let IrExpr::TypeOp {
                        op: krusty::ir::IrTypeOp::ImplicitCoercion,
                        arg: deeper,
                        ..
                    } = self.ir.expr(inner)
                    {
                        if let Some(result) = self.erased_reference_result(inner) {
                            return Some(result);
                        }
                        inner = *deeper;
                    }
                }
                // Keep the declaration-side erasure until the consumer chooses its physical type.
                // This is not limited to `Object`: `T : Comparable<T>` arrives as `Comparable`.
                // A String-only consumer casts that slot once to `String`; a consumer of the bound
                // itself uses it unchanged instead of casting to `String` and back to `Comparable`.
                // A real call records its descriptor result in `physical_types`; only its erased
                // top is this generic-result contract. A call recorded as inline can instead
                // retain its declaration's non-top erased bound while the JVM splicer replaces
                // it. Once inlining has removed the producer, `value_ty` reads that same active
                // body-local slot.
                let inline_producer = matches!(
                    self.ir.expr(*arg),
                    IrExpr::Call {
                        callee: call_callee,
                        ..
                    } if matches!(&**call_callee, krusty::ir::Callee::Static { inline, .. } if inline.can_inline()));
                // Without a recorded result the producer's own value type is the slot. An erased
                // top is the generic-result contract, and so is a declaration result coercion
                // whose call still owns its recorded bound slot (`<T : Base>` returns `Base`, read
                // as `Both`): kotlinc narrows either only for a consumer that needs the narrower
                // type, so `===`, `== null`, and an `Any` or `Base` consumer take no `checkcast`.
                // Any other narrower slot is a smart cast (`p.type` proven `Ref.Cls`), which this
                // coercion itself checks. A slot the coercion rebuilds rather than narrows (an
                // annotation's stored `Class` read as `KClass`) is a representation, not a bound.
                // A call bound to a wider JVM signature than the provider declared (a class's
                // `get(Object)` bridge over its typed `get(String)`) leaves that signature's
                // result.
                let slot = self
                    .erased_override_result(*arg)
                    .or_else(|| self.ir.physical_type(*arg))
                    .unwrap_or_else(|| self.value_ty(*arg));
                if !jvm_is_erased_top(ir_ty_to_jvm(&slot))
                    && !inline_producer
                    && (!self.retains_declaration_result_slot(expression, *arg, slot)
                        || crate::annotation_kclass::is_kclass_storage_read(*type_operand, slot))
                {
                    return None;
                }
                narrows(slot, *type_operand).then_some(ErasedResult::Coerced { call: *arg, slot })
            }
            // `!!` checks a call's erased result in the slot that holds it; a consumer that needs
            // a narrower type casts the checked value, as it casts the call's own result.
            IrExpr::NotNullAssert { operand, .. } => match self.erased_reference_result(*operand) {
                Some(ErasedResult::Coerced { slot, .. }) => Some(ErasedResult::OverriddenCall {
                    key: expression,
                    slot,
                }),
                // A mutable captured variable's checked read stays in the cell's `Object` slot.
                _ => matches!(
                    self.ir.expr(*operand),
                    krusty::ir::IrExpr::RefGet { elem, .. } if narrows_object(*elem)
                )
                .then_some(ErasedResult::SharedCellAssertion),
            },
            krusty::ir::IrExpr::InvokeFunction { ret, .. } => {
                (!matches!(*ret, Ty::Unit | Ty::Nothing)
                    && narrows(Ty::obj("java/lang/Object"), *ret))
                .then_some(ErasedResult::Invocation)
            }
            krusty::ir::IrExpr::RefGet { holder, elem } if narrows_object(*elem) => {
                Some(ErasedResult::SharedCell {
                    holder: *holder,
                    elem: *elem,
                })
            }
            _ => {
                if self.boxed_call_result(expression).is_none() {
                    if let Some(slot) = self.erased_override_result(expression) {
                        if !super::value_emission::is_unit_or_void_result(value)
                            && narrows(slot, value)
                        {
                            let key = match self.ir.expr(expression) {
                                IrExpr::PropertyRead {
                                    operation: Some(op),
                                    ..
                                } => *op,
                                _ => expression,
                            };
                            return Some(ErasedResult::OverriddenCall { key, slot });
                        }
                    }
                }
                None
            }
        }
    }

    /// The copied body's coercion of a suspension point to the callee's declared result, when
    /// `expression` is a same-module inline function's expansion whose value is that coercion.
    /// Only a suspend callee's body can yield a suspension point; its JVM result is `Object`.
    fn copied_suspension_result(
        &self,
        expression: krusty::ir::ExprId,
    ) -> Option<krusty::ir::ExprId> {
        if !self.opens_same_module_function_frame(expression) {
            return None;
        }
        let mut value = expression;
        while let IrExpr::Block {
            value: Some(inner), ..
        } = self.ir.expr(value)
        {
            value = *inner;
        }
        match self.ir.expr(value) {
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if ir_ty_to_jvm(type_operand).is_reference()
                && self.erased_suspension_point(*arg).is_some() =>
            {
                Some(value)
            }
            _ => None,
        }
    }

    /// The erased declaration result a dispatch receiver reads through implicit coercions alone
    /// (`h.get().base()` on `Simple<Both>` upcasts the `Both` result to the declaring `Base`).
    /// The call narrows that result to the class it names; the coercions between change nothing
    /// the JVM sees.
    pub(super) fn erased_dispatch_receiver(
        &self,
        mut receiver: krusty::ir::ExprId,
    ) -> Option<krusty::ir::ExprId> {
        loop {
            if matches!(
                self.erased_reference_result(receiver),
                Some(
                    ErasedResult::Coerced { .. }
                        | ErasedResult::OverriddenCall { .. }
                        | ErasedResult::BlockValue {
                            inner: ErasedBlockValue::OverriddenCall { .. },
                            ..
                        }
                )
            ) {
                return Some(receiver);
            }
            match self.ir.expr(receiver) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if ir_ty_to_jvm(type_operand).is_reference() => receiver = *arg,
                _ => return None,
            }
        }
    }

    /// The call and erased `Object` slot of a generic result that checked IR narrows to a scalar
    /// (`Holder<Int>.get()` read as `Int`). Its value is already the box a reference consumer takes.
    pub(super) fn erased_scalar_result(
        &self,
        mut expression: krusty::ir::ExprId,
    ) -> Option<(krusty::ir::ExprId, Ty)> {
        loop {
            if let Some(inner) = self
                .ir
                .negated_operand(expression)
                .and_then(|neg| self.ir.negated_operand(neg))
            {
                expression = inner;
            } else if let krusty::ir::IrExpr::Block {
                stmts,
                value: Some(inner),
            } = self.ir.expr(expression)
            {
                // A lambda body's value: a block of no statements around the coercion.
                if !stmts.is_empty() {
                    return None;
                }
                expression = *inner;
            } else {
                break;
            }
        }
        let krusty::ir::IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(expression)
        else {
            return None;
        };
        // The coroutine transformer closes a suspension point at its declared result before the
        // comparison consumes it. A primitive result is therefore already unboxed here even
        // though the call's original descriptor returned `Object`; preserving that erased slot
        // would make `areEqual(Object, Object)` consume a scalar.
        if self.transformed_result(*arg).is_some() {
            return None;
        }
        let slot = self.ir.physical_type(*arg)?;
        (jvm_is_erased_top(ir_ty_to_jvm(&slot)) && ir_ty_to_jvm(type_operand).is_jvm_scalar())
            .then_some((*arg, slot))
    }

    /// Emit an erased scalar result consumed by a reference `slot` as the box its callee returned,
    /// answering the erased slot it occupies. kotlinc coerces the call's own `Object` value
    /// straight to the slot (`StackValue.coerce(Object, Object)` writes nothing), so the
    /// substituted primitive is never materialized. `None`, with nothing emitted, for any other
    /// operand or a scalar slot.
    pub(super) fn emit_erased_scalar_box(
        &mut self,
        expression: krusty::ir::ExprId,
        slot: Ty,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let slot_jvm = ir_ty_to_jvm(&slot);
        if !slot_jvm.is_reference() {
            return None;
        }
        if let Some(boxed) = self.emit_boxed_scalar_read(expression, code) {
            return Some(boxed);
        }
        if let Some(erased) = self.emit_erased_invocation_box(expression, slot, code) {
            return Some(erased);
        }
        let (call, erased) = self.erased_scalar_result(expression)?;
        self.emit_value(call, code);
        Some(erased)
    }

    /// The function-value half of [`Self::emit_erased_scalar_box`]: an invocation whose checked
    /// result is a scalar still hands a reference `slot` the box `FunctionN.invoke` returned.
    pub(super) fn emit_erased_invocation_box(
        &mut self,
        expression: krusty::ir::ExprId,
        slot: Ty,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let slot = ir_ty_to_jvm(&slot);
        let (invoke, ret) = self.erased_invocation_box(expression)?;
        if !slot.is_reference()
            || self.transformed_result(invoke).is_some()
            || matches!(ret, Ty::Unit | Ty::Nothing)
            || !(ir_ty_to_jvm(&ret).is_jvm_scalar()
                || (self.is_value_class_ty(&ret) && jvm_is_erased_top(slot)))
        {
            return None;
        }
        self.erased_results.insert(invoke);
        self.emit_value(invoke, code);
        self.erased_results.remove(&invoke);
        Some(Ty::obj("java/lang/Object"))
    }

    fn erased_invocation_box(
        &self,
        expression: krusty::ir::ExprId,
    ) -> Option<(krusty::ir::ExprId, Ty)> {
        match *self.ir.expr(expression) {
            IrExpr::InvokeFunction { ret, .. } => Some((expression, ret)),
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                let IrExpr::InvokeFunction { ret, .. } = *self.ir.expr(arg) else {
                    return None;
                };
                let preserves_box = jvm_is_erased_top(ir_ty_to_jvm(&type_operand))
                    || type_operand.non_null() == ret.non_null()
                    || type_operand.non_null().is_ty_param()
                    || ir_ty_to_jvm(&type_operand) == ir_ty_to_jvm(&ret);
                preserves_box.then_some((arg, ret))
            }
            _ => None,
        }
    }

    /// Whether checked primitive equality consumes an ordinary JVM wrapper retained by an exact
    /// value-class underlying-property read. The frontend's equality mode remains authoritative;
    /// this is only the JVM representation choice for those already-selected operands. An
    /// ordinary generic call result and an unsigned/value-class box must be unboxed instead, even
    /// though all three producers have an erased `Object` descriptor.
    pub(super) fn primitive_equality_uses_erased_wrapper(
        &self,
        mode: Option<krusty::ir::EqualityMode>,
        lhs: krusty::ir::ExprId,
        rhs: krusty::ir::ExprId,
    ) -> bool {
        mode == Some(krusty::ir::EqualityMode::Primitive)
            && [lhs, rhs].into_iter().any(|operand| {
                self.erased_scalar_result(operand).is_some()
                    && self.erased_wrapper_property_coercion(operand)
                    || self.wide_function_invocation_result(operand)
            })
    }

    /// Whether `expression` reads, through implicit coercions alone, the result of invoking a
    /// function value wider than `Function22`. kotlinc compares that `FunctionN.invoke` result as
    /// the wrapper it returned (`Intrinsics.areEqual`), where a numbered function's result is
    /// unboxed first.
    pub(super) fn wide_function_invocation_result(
        &self,
        mut expression: krusty::ir::ExprId,
    ) -> bool {
        loop {
            match self.ir.expr(expression) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => expression = *arg,
                // A suspension the coroutine transformer closes is already unboxed at its result.
                IrExpr::InvokeFunction { args, .. } => {
                    return krusty::jvm::names::uses_function_n(args.len())
                        && self.transformed_result(expression).is_none();
                }
                _ => return false,
            }
        }
    }

    /// Whether an implicit-coercion chain contains the exact generic-property read that retained
    /// an ordinary JVM wrapper. Checked lowering can add one coercion and value-class realization
    /// another; neither changes which recorded producer occupies the erased slot.
    fn erased_wrapper_property_coercion(&self, mut expression: krusty::ir::ExprId) -> bool {
        loop {
            if self
                .ir
                .jvm_erased_primitive_wrapper_values
                .contains(&expression)
            {
                return true;
            }
            match self.ir.expr(expression) {
                krusty::ir::IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => expression = *arg,
                _ => return false,
            }
        }
    }

    /// Whether `ty` names a `@JvmInline value class`, whose values use a backend-owned carrier.
    pub(super) fn is_value_class_ty(&self, ty: &Ty) -> bool {
        ty.non_null()
            .obj_internal()
            .is_some_and(|fq_name| crate::value_classes::is_boxed_value_class(self.ir, fq_name))
    }

    /// The declaration interface implemented by this exact generated physical carrier.
    pub(super) fn annotation_implementation_interface(&self, physical: Ty) -> Option<TypeName> {
        let owner = physical.non_null().obj_internal()?;
        crate::annotation_constructions::implementation_interface(self.ir, owner)
    }

    /// Materialize an erased reference or generated annotation value at its consumption type.
    pub(super) fn narrow_on_stack(&mut self, source: Ty, expected: Ty, code: &mut CodeBuilder) {
        let source = ir_ty_to_jvm(&source);
        let annotation_implementation = source
            .obj_internal()
            .and_then(|owner| self.ir.class_id_by_name(owner))
            .is_some_and(|class| self.ir.classes[class as usize].annotation_impl_of.is_some());
        if !jvm_is_erased_top(source) && !annotation_implementation {
            return;
        }
        let expected = ir_ty_to_jvm(&expected);
        if !expected.is_reference() || krusty::jvm::names::same_type_descriptor(source, expected) {
            return;
        }
        let internal = krusty::jvm::names::instanceof_internal_name(expected);
        if internal != "java/lang/Object" {
            let class = self.cw.class_ref(&internal);
            code.checkcast(class);
        }
    }

    /// Adapt one semantic value to the physical slot named by a JVM descriptor. Wrapper identity
    /// and primitive carriers are backend facts; core has already selected the callable.
    pub(super) fn adapt_physical_operand(
        &mut self,
        source: Ty,
        semantic: Ty,
        destination_semantic: Option<Ty>,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        // `source` comes from `value_ty`/a spill slot and is already the verifier-visible stack type.
        // Re-running semantic erasure here would turn the boxed `Obj("kotlin/Int")` back into scalar
        // `Int` and box it a second time.
        let source_jvm = source;
        krusty::trace_compiler!(
            "value_classes",
            "descriptor operand source={source:?} semantic={semantic:?} jvm={source_jvm:?} physical={physical:?}"
        );
        if self.materialize_unit(source_jvm, physical, code) {
            return;
        }
        // A checked value-class value can reach a physical carrier slot as its BOX object (for
        // example, an element read from `Collection<Item>` inside an inlined `all` lambda). Primitive
        // wrapper unboxing is not applicable: `Item` is not `Integer`, even when its carrier is `int`.
        let boxed_value_class = semantic.non_null().obj_internal().filter(|classifier| {
            source_jvm.non_null().obj_internal() == Some(*classifier)
                && self.is_value_class_ty(&semantic)
        });
        let carrier_ty = boxed_value_class.and_then(|classifier| {
            crate::value_classes::boxed_value_class_carrier(self.ir, classifier)
        });
        if let (Some(classifier), Some(carrier_ty)) = (boxed_value_class, carrier_ty) {
            let carrier = jvm_declared_ty(&carrier_ty);
            // A reference supertype/generic descriptor consumes the BOX itself. Unbox only when the
            // selected descriptor consumes this value class's actual carrier.
            // A nullable destination over a carrier that has a null of its own or a scalar carrier is the box too.
            // With no destination named, the descriptor decides, and `Object` holds the box as
            // well as a carrier: a merge of several classes keeps the box it was given.
            let destination_is_concrete_value_class = destination_semantic.map_or(
                !super::declaration_types::jvm_is_erased_top(carrier),
                |destination| {
                    destination.non_null().obj_internal() == Some(classifier)
                        && !(destination.is_nullable()
                            && (carrier_ty.is_nullable() || carrier_ty.is_jvm_scalar()))
                },
            );
            // The box and the carrier of a primitive-array value class share a descriptor.
            // A physical stamp that still names the value class is the box; unboxing it deletes
            // a `box-impl` just emitted for a supertype coercion.
            let physical_is_box = physical.non_null().obj_internal() == Some(classifier);
            if destination_is_concrete_value_class
                && !physical_is_box
                && krusty::jvm::names::same_type_descriptor(carrier, physical)
            {
                let descriptor = format!("(){}", type_descriptor(carrier));
                let method = self
                    .cw
                    .methodref(&classifier.render(), "unbox-impl", &descriptor);
                code.invokevirtual(method, 0, slot_words(carrier) as i32);
            } else if destination_semantic.is_some_and(declared_generic_shape) {
                // See `coerce_declared_reference`.
                self.checkcast_box(classifier, physical, code);
            }
            return;
        }
        if source_jvm.is_jvm_scalar() && physical.is_reference() {
            let semantic = if physical.non_null().is_unsigned() {
                physical.non_null()
            } else {
                semantic
            };
            self.box_scalar_as_reference(semantic, source_jvm, physical, code);
        } else if source_jvm.is_reference() && physical.is_jvm_scalar() {
            unbox_prim_from(
                self.cw,
                code,
                source_jvm,
                semantic_scalar_adapter(semantic, physical),
            );
        } else if source_jvm.is_jvm_scalar() && physical.is_jvm_scalar() {
            // An unsigned value already carries its exact bit pattern (a `UByte` literal is the
            // `int` constant 0..=255); kotlinc stores it without narrowing.
            if !semantic.non_null().is_unsigned() {
                emit_num_conv(source_jvm, physical, code);
            }
        } else if source_jvm.is_reference() && physical.is_reference() {
            self.coerce_declared_reference(source_jvm, destination_semantic, physical, code);
        }
    }

    /// [`Self::coerce_reference_on_stack`] into a slot whose declared, unsubstituted type is
    /// `declared`. kotlinc's implicit-cast inserter casts an argument that is not a subtype of the
    /// declared parameter (`Z` passed as `Iterable<T>` or `I<out T>`); the cast survives
    /// value-class boxing as a `checkcast` of the box.
    pub(super) fn coerce_declared_reference(
        &mut self,
        source: Ty,
        declared: Option<Ty>,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        match self.value_class_box(source) {
            Some(classifier) if declared.is_some_and(declared_generic_shape) => {
                self.checkcast_box(classifier, physical, code);
            }
            _ => self.coerce_reference_on_stack(source, physical, code),
        }
    }

    /// The value class whose box `source` is on the stack.
    fn value_class_box(&self, source: Ty) -> Option<krusty::types::TypeName> {
        let source = source.non_null();
        source
            .obj_internal()
            .filter(|_| self.is_value_class_ty(&source))
    }

    /// Cast a value-class box to the reference `physical` slot unless that slot is `Object` or
    /// the box's own class.
    fn checkcast_box(
        &mut self,
        classifier: krusty::types::TypeName,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        let physical = ir_ty_to_jvm(&physical);
        if !physical.is_reference() || physical.non_null().obj_internal() == Some(classifier) {
            return;
        }
        let internal = krusty::jvm::names::instanceof_internal_name(physical);
        if internal != "java/lang/Object" {
            let class = self.cw.class_ref(&internal);
            code.checkcast(class);
        }
    }

    /// Materialize a scalar's wrapper at the consumer's reference type. The declared physical
    /// slot can retain a generic bound even when the checked argument is a concrete scalar.
    pub(super) fn box_scalar_as_reference(
        &mut self,
        semantic: Ty,
        physical: Ty,
        target: Ty,
        code: &mut CodeBuilder,
    ) {
        let scalar = semantic_scalar_adapter(semantic, physical);
        box_prim_free(self.cw, code, scalar);
        // kotlinc coerces the materialized wrapper even when this widens it to Number or
        // Comparable. Object and the same wrapper need no cast; unsigned carriers have their
        // own value-class adaptation instead of ordinary reference coercion.
        if let Some(wrapper) = scalar.jvm_boxed_ref() {
            self.coerce_reference_on_stack(wrapper, target, code);
        }
    }

    /// kotlinc's `StackValue.coerce` between two references: materialize a value at the consumer's
    /// reference type whether that narrows erased `Object` or widens a subtype. `Object`, null, and a
    /// diverging value need no cast.
    pub(super) fn coerce_reference_on_stack(
        &mut self,
        source: Ty,
        target: Ty,
        code: &mut CodeBuilder,
    ) {
        if self.materialize_unit(source, ir_ty_to_jvm(&target), code) {
            return;
        }
        match self.reference_coercion(source, target) {
            ReferenceCoercion::Unchanged => {}
            ReferenceCoercion::Cast(internal) => {
                // kotlinc's `StackValue.coerce` boxes the target as an ASM type without its type
                // mapper, so a nested class only this cast names gets no `InnerClasses` row.
                let class = if self.inline_only_operand_cast {
                    self.cw.type_operand_class_ref(&internal)
                } else {
                    self.cw.class_ref(&internal)
                };
                code.checkcast(class);
            }
            ReferenceCoercion::Carried => self.narrow_on_stack(source, target, code),
        }
    }

    /// A Unit-valued operation leaves nothing on the stack (`V`). A reference consumer receives the
    /// `kotlin/Unit` singleton, as kotlinc's `StackValue.coerce` from `VOID_TYPE` does. Answers
    /// whether it pushed it.
    pub(super) fn materialize_unit(
        &mut self,
        source: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        if source != Ty::Unit || !physical.is_reference() {
            return false;
        }
        let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        code.getstatic(unit, 1);
        true
    }

    /// What `coerce_reference_on_stack` does to a `source` value consumed as `target`, so a
    /// pre-emission fact about the value's verifier type can follow the same decision.
    pub(super) fn reference_coercion(&self, source: Ty, target: Ty) -> ReferenceCoercion {
        if matches!(source.non_null(), Ty::Null | Ty::Nothing) {
            return ReferenceCoercion::Unchanged;
        }
        // A carried value-class *source* (such as `Z.box-impl(x)`) stays `Carried` so boxing
        // directly into a supertype (`IFoo`) emits no extra `checkcast`. A non-primitive-array
        // value-class *target* (or nullable unsigned wrapper) whose JVM type is a reference names
        // that box class directly, so narrowing from `Object` or an erased bound (`IFoo`) follows
        // ordinary reference coercion (`Cast`).
        if self.is_carried_value(source)
            || (self.is_carried_value(target) && !self.is_boxed_reference_target(target))
        {
            return ReferenceCoercion::Carried;
        }
        let (from, to) = (ir_ty_to_jvm(&source), ir_ty_to_jvm(&target));
        let (from_descriptor, to_descriptor) = (type_descriptor(from), type_descriptor(to));
        if !from.is_reference() || !to.is_reference() || from_descriptor == to_descriptor {
            return ReferenceCoercion::Unchanged;
        }
        if is_array_widening_to_object_elements(&from_descriptor, &to_descriptor) {
            return ReferenceCoercion::Unchanged;
        }
        let internal = krusty::jvm::names::instanceof_internal_name(to);
        if internal == "java/lang/Object" {
            ReferenceCoercion::Unchanged
        } else {
            ReferenceCoercion::Cast(internal)
        }
    }

    /// Whether `ty` is a boxed value-class or nullable unsigned wrapper whose erased JVM type
    /// (`ir_ty_to_jvm`) directly names that box class (excluding primitive-array value classes
    /// such as `kotlin/UIntArray`, whose erased descriptor is the array carrier `[I`).
    fn is_boxed_reference_target(&self, ty: Ty) -> bool {
        if ty.is_nullable() && ty.non_null().is_unsigned() {
            return true;
        }
        ty.non_null().obj_internal().is_some_and(|name| {
            crate::value_classes::is_boxed_value_class(self.ir, name)
                && krusty::types::prim_array_element(name).is_none()
        })
    }

    /// A value class or unsigned type (or an array of one) is carried as its underlying value,
    /// which the erased type does not name. Its representation belongs to the value-class adapter.
    pub(super) fn is_carried_value(&self, mut ty: Ty) -> bool {
        loop {
            ty = ty.non_null();
            if ty.is_unsigned() || self.is_value_class_ty(&ty) {
                return true;
            }
            match ty.array_elem() {
                Some(element) => ty = element,
                None => return false,
            }
        }
    }

    /// kotlinc's `castForReified`: a result join materializes each branch at its own type, and a branch
    /// whose class already is that type still casts to it when the branch's type names a reified
    /// type parameter (`PromisedValue.materializeAt`). A call that inlines the body specializes the
    /// branch's own cast to the type argument, and the join still sees the erasure in every branch.
    /// `StackValue.coerce` casts to no `Object`, and the redundant-cast pass keeps these casts only
    /// in a method that still holds a reified-operation marker, as kotlinc's does.
    pub(super) fn cast_reified_branch(
        &mut self,
        branch: u32,
        result_ty: Ty,
        code: &mut CodeBuilder,
    ) {
        if code.is_dead() || !result_ty.is_reference() {
            return;
        }
        let reified = self
            .ir
            .logical_type(branch)
            .is_some_and(|ty| crate::reified_operations::names_reified_type_parameter(self.ir, ty));
        let class = krusty::jvm::names::instanceof_internal_name(result_ty);
        let branch_class = krusty::jvm::names::instanceof_internal_name(self.uncoerced_ty(branch));
        if reified && class != "java/lang/Object" && class == branch_class {
            let class = self.cw.class_ref(&class);
            code.checkcast(class);
        }
    }

    /// The class `expression` leaves before the coercion from a generic call's erased result to
    /// its substituted type, which kotlinc materializes as a branch's own `coerce`.
    fn uncoerced_ty(&self, expression: u32) -> Ty {
        match self.ir.expr(expression) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.ir.physical_type(*arg),
            _ => None,
        }
        .unwrap_or_else(|| self.value_ty(expression))
    }

    pub(super) fn adapt_physical_operand_for(
        &mut self,
        expression: krusty::ir::ExprId,
        source: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        let semantic = self.ir.logical_type(expression).unwrap_or(source);
        self.adapt_physical_operand(source, semantic, None, physical, code);
    }

    pub(super) fn adapt_physical_call_operand_for(
        &mut self,
        call_expression: krusty::ir::ExprId,
        parameter_index: usize,
        expression: krusty::ir::ExprId,
        source: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        if self
            .default_call_operands
            .is_continuation(call_expression, parameter_index)
        {
            return;
        }
        let semantic = self.ir.logical_type(expression).unwrap_or(source);
        let destination_semantic = self
            .ir
            .call_declared_params
            .get(&call_expression)
            .and_then(|parameters| parameters.get(parameter_index))
            .copied();
        self.adapt_physical_operand(source, semantic, destination_semantic, physical, code);
        self.cast_asserted_array(expression, source, physical, code);
    }

    /// kotlinc casts an array its implicit not-null cast checked to the erasure of the parameter
    /// receiving it (`T[]` is `Object[]`), although the verifier accepts the narrower array.
    /// Every other widening to `Object` elements stays uncast.
    pub(super) fn cast_asserted_array(
        &mut self,
        expression: krusty::ir::ExprId,
        source: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        let mut asserted = expression;
        while let krusty::ir::IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(asserted)
        {
            asserted = *arg;
        }
        let implicit = matches!(
            self.ir.expr(asserted),
            krusty::ir::IrExpr::NotNullAssert { check, .. } if check.is_implicit()
        );
        let (source, physical) = (ir_ty_to_jvm(&source), ir_ty_to_jvm(&physical));
        if implicit
            && is_array_widening_to_object_elements(
                &type_descriptor(source),
                &type_descriptor(physical),
            )
            && !krusty::jvm::names::same_type_descriptor(source, physical)
        {
            let class = krusty::jvm::names::instanceof_internal_name(physical);
            let class = self.cw.class_ref(&class);
            code.checkcast(class);
        }
    }

    pub(super) fn adapt_physical_constructor_operand_for(
        &mut self,
        construction: krusty::ir::ExprId,
        parameter_index: usize,
        expression: krusty::ir::ExprId,
        source: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) {
        let semantic = self.ir.logical_type(expression).unwrap_or(source);
        let destination_semantic =
            self.ir
                .construction_declared_params(construction)
                .and_then(|parameters| {
                    super::capture_order::physical_for(
                        self.ir,
                        self.constructed_class(construction),
                        parameters.to_vec(),
                    )
                    .get(parameter_index)
                    .copied()
                });
        self.adapt_physical_operand(source, semantic, destination_semantic, physical, code);
    }

    pub(super) fn constructor_physical_params(
        &self,
        construction: krusty::ir::ExprId,
        descriptor: &str,
    ) -> Vec<Ty> {
        let owner = self.constructed_class(construction);
        let checked = self
            .ir
            .construction_declared_params(construction)
            .map(|params| super::capture_order::physical_for(self.ir, owner, params.to_vec()));
        krusty::jvm::physical_type::constructor_operand_tys(descriptor, checked.as_deref())
            .expect("constructor descriptor must be valid")
    }

    /// The class a construction builds; its checked parameters lead with that class's captures.
    fn constructed_class(&self, construction: krusty::ir::ExprId) -> krusty::types::TypeName {
        let krusty::ir::IrExpr::New { internal, .. } = &self.ir.exprs[construction as usize] else {
            panic!("malformed IR: constructor operands of a non-construction expression");
        };
        *internal
    }
}

/// A declared parameter type that names a type parameter without being one (`Iterable<T>`,
/// `I<out T>`). No concrete argument is a subtype of it before substitution; a bare `T` is checked
/// against its bound instead.
fn declared_generic_shape(declared: Ty) -> bool {
    !declared.non_null().is_ty_param() && krusty::types::ty_mentions_any_param(declared)
}

/// Between arrays of the same dimension count, an `Object` element needs no cast: the value
/// already is an array of references, as kotlinc's `StackValue.coerce` leaves it.
pub(super) fn is_array_widening_to_object_elements(from: &str, to: &str) -> bool {
    let dimensions = |descriptor: &str| descriptor.bytes().take_while(|&b| b == b'[').count();
    dimensions(from) > 0
        && dimensions(from) == dimensions(to)
        && to[dimensions(to)..] == *"Ljava/lang/Object;"
}
