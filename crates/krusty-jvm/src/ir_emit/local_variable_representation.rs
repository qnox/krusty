//! JVM local storage and initializer slot ownership.
//!
//! Common IR retains the declared semantic type and the parser-supplied zero placeholder. An inline
//! expansion may specialize the local's semantic type, but that does not change the JVM erasure of
//! the declaration that owns its slot. This boundary chooses both the erased slot and its matching
//! physical zero; common lowering never rewrites a semantic type to encode either decision.
//! A safe-cast snapshot of a reference cell likewise retains the holder field's erased slot until
//! the type test chooses its result. Ordinary source declarations still materialize their type.

use super::block_scope::spliced_lambda_implementation;
use super::operand_representation::is_array_widening_to_object_elements;
use super::*;
use krusty::ir::{ExprId, FunId, IrDebugLocalProvenance, IrExpr, IrInlineLocalRole};
use krusty::types::TyKind;

/// Whether `declaration` binds an omitted parameter to a copy of its default.
pub(super) fn is_defaulted_parameter(ir: &IrFile, declaration: ExprId) -> bool {
    matches!(
        ir.debug_local_provenance(declaration),
        Some(IrDebugLocalProvenance::InlineValue {
            role: IrInlineLocalRole::DefaultedValue,
            ..
        })
    )
}

/// The JVM type of the slot a `Variable` declaration owns. A declaration always stores a value, so
/// semantic `Unit` is the `kotlin/Unit` reference and semantic `Nothing` is the `java/lang/Void`
/// reference (1 slot word each); only a callable's control-flow return is `V`. Every reader of a
/// declaration's representation asks here: the live slot map when the slot is entered, and the
/// body-wide declaration table ([`super::collect_body_var_types`]) once its scope has closed or
/// before it opens.
pub(super) fn slot_type(ir: &IrFile, declaration: ExprId, semantic: Ty) -> Ty {
    if let Some((_, _, slot)) = shared_cell_snapshot(ir, declaration) {
        return slot;
    }
    if let Some(element) = spliced_cell_element(ir, declaration) {
        return crate::shared_captures::holder_ty(&element);
    }
    if let Some(wrapper) = enhanced_scalar_elvis_wrapper(ir, declaration, semantic) {
        return wrapper;
    }
    let declared = ir
        .deferred_local_types
        .get(&declaration)
        .copied()
        .unwrap_or(semantic);
    let slot = match ir_ty_to_jvm(&stored_value_ty(declared)) {
        Ty::Unit => Ty::obj("kotlin/Unit"),
        Ty::Nothing => Ty::obj("java/lang/Void"),
        slot => slot,
    };
    erased_inline_parameter_slot(ir, declaration, semantic).unwrap_or(slot)
}

/// The element of the cell a spliced lambda's capture local holds: the local's initializer reads
/// the class field that stores the cell, so the local is the cell and not the captured value.
fn spliced_cell_element(ir: &IrFile, declaration: ExprId) -> Option<Ty> {
    let IrExpr::Variable {
        init: Some(initializer),
        ..
    } = ir.expr(declaration)
    else {
        return None;
    };
    matches!(ir.expr(*initializer), IrExpr::GetField { .. })
        .then(|| ir.shared_cell_element(*initializer))
        .flatten()
}

/// kotlinc's JVM type mapper keeps a primitive carrying `EnhancedNullability` at its wrapper
/// (`java/lang/Integer` for `Int`). An elvis temporary over such a call therefore holds the
/// wrapper reference so the null check runs against the Java result before unboxing.
fn enhanced_scalar_elvis_wrapper(ir: &IrFile, declaration: ExprId, semantic: Ty) -> Option<Ty> {
    if !ir.elvis_temporaries.contains_key(&declaration) {
        return None;
    }
    let wrapper = semantic.jvm_boxed_ref()?;
    let IrExpr::Variable {
        init: Some(initializer),
        ..
    } = ir.expr(declaration)
    else {
        return None;
    };
    let produced = match ir.expr(*initializer) {
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => *arg,
        _ => *initializer,
    };
    let physical = ir.physical_type(produced)?;
    (ir.is_enhanced_value(produced) && ir_ty_to_jvm(&physical).is_reference()).then_some(wrapper)
}

/// A safe cast snapshots an object cell's field before testing it, without narrowing that field
/// to the captured variable's semantic type. Named locals and primitive cells keep their storage.
fn shared_cell_snapshot(ir: &IrFile, declaration: ExprId) -> Option<(ExprId, Ty, Ty)> {
    if !ir.safe_cast_temporaries.contains(&declaration) {
        return None;
    }
    let IrExpr::Variable {
        init: Some(initializer),
        named: false,
        ..
    } = ir.expr(declaration)
    else {
        return None;
    };
    let IrExpr::RefGet { holder, elem } = ir.expr(*initializer) else {
        return None;
    };
    let (_, descriptor) = crate::shared_captures::holder_class(elem);
    let slot = krusty::jvm::physical_type::descriptor_operand_ty(descriptor);
    (ir_ty_to_jvm(elem).is_reference() && slot.is_reference()).then_some((*holder, *elem, slot))
}

/// The verifier type of an inlined type-parameter value.
///
/// kotlinc stores that parameter as its erased bound (`T : AutoCloseable?` is `AutoCloseable`, an
/// unconstrained `T` is `Object`) and `checkcast`s back to the call-site type at each use; the
/// redundant-checkcast pass removes the casts of a value whose class is exactly that type. A
/// primitive specialization is boxed into the erased bound, as kotlinc boxes `true.also { }`'s
/// receiver and unboxes it for each use; the redundant-boxing pass removes the pair when every use
/// unboxes.
fn erased_inline_parameter_slot(ir: &IrFile, declaration: ExprId, semantic: Ty) -> Option<Ty> {
    let declared = ir.inline_declared_type(declaration)?;
    if !declared.non_null().is_ty_param() {
        return None;
    }
    let erased = ir_ty_to_jvm(&stored_value_ty(declared));
    let specialized = ir_ty_to_jvm(&stored_value_ty(semantic));
    if !erased.is_reference() || erased == specialized {
        return None;
    }
    if !specialized.is_reference() {
        // Only a built-in primitive boxes to its wrapper; an unsigned or value class specialization
        // has its own box class.
        let primitive = stored_value_ty(semantic);
        return (primitive.scalar_value_repr() == Some(primitive)).then_some(erased);
    }
    Some(erased)
}

/// The built-in primitive a declaration holds boxed in its erased inline type-parameter slot.
pub(super) fn boxed_scalar_slot(ir: &IrFile, declaration: ExprId, semantic: Ty) -> Option<Ty> {
    if spliced_cell_element(ir, declaration).is_some() {
        return None;
    }
    let primitive = ir_ty_to_jvm(&stored_value_ty(semantic));
    (primitive.scalar_value_repr() == Some(primitive)
        && slot_type(ir, declaration, semantic).is_reference())
    .then_some(primitive)
}

/// Whether `initializer` is the parser's synthetic default of a declaration written without one.
/// Only that default is replaced. A captured deferred local's holder (`RefNew`) is real storage:
/// substituting `null` makes the later `element` write throw.
fn is_deferred_zero(ir: &IrFile, declaration: ExprId, initializer: ExprId) -> bool {
    ir.deferred_local_types.contains_key(&declaration)
        && matches!(ir.expr(initializer), IrExpr::Const(_))
}

/// Whether `root` constructs an anonymous object regenerated into this caller. Its captured
/// locals are emitted while the initializer runs, above the variable that receives the object.
pub(super) fn initializer_constructs_regenerated_anonymous(ir: &IrFile, root: ExprId) -> bool {
    let mut pending = vec![root];
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::New { internal, .. } = ir.expr(expression) {
            let regenerated = ir.class_id_by_name(*internal).is_some_and(|class| {
                let class = &ir.classes[class as usize];
                class.is_anonymous_object && !class.is_source_declared
            });
            if regenerated {
                return true;
            }
        }
        if !matches!(ir.expr(expression), IrExpr::Lambda { .. }) {
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
    }
    false
}

fn emit_deferred_zero(
    ir: &IrFile,
    declaration: ExprId,
    initializer: ExprId,
    slot: Ty,
    code: &mut CodeBuilder,
    classes: &mut ClassWriter,
) -> bool {
    if !is_deferred_zero(ir, declaration, initializer) {
        return false;
    }
    push_zero(slot, code, classes);
    true
}

impl Emitter<'_> {
    /// The callee's `$default` stub owns every parameter's slot before it evaluates any default, so
    /// the omitted parameters among `statements` take theirs together, ahead of the temporaries
    /// their defaults use.
    pub(super) fn reserve_defaulted_parameter_slots(&mut self, statements: &[u32]) {
        self.copied_frames.default_slots.clear();
        for &statement in statements {
            if matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::DefaultLambdaBranch)
            ) {
                self.reserve_default_lambda_slot(statement);
            } else if let Some((index, statement)) =
                self.defaulted_parameters(&[statement]).into_iter().next()
            {
                self.reserve_defaulted_parameter_slot(index, statement);
            }
        }
    }

    /// An omitted inline lambda parameter owns a slot in the `$default` stub, though the inliner
    /// expands the lambda in place and nothing is stored there.
    fn reserve_default_lambda_slot(&mut self, branch: u32) {
        self.frame.enter(
            super::frame_map::FrameKey::InlineFrameMarker(branch),
            Ty::obj("java/lang/Object"),
        );
    }

    /// The omitted parameters among `statements`, by the index of the local that holds each.
    pub(super) fn defaulted_parameters(&self, statements: &[u32]) -> Vec<(u32, u32)> {
        statements
            .iter()
            .filter(|&&statement| is_defaulted_parameter(self.ir, statement))
            .filter_map(|&statement| match *self.ir.expr(statement) {
                IrExpr::Variable { index, .. } => Some((index, statement)),
                _ => None,
            })
            .collect()
    }

    fn reserve_defaulted_parameter_slot(&mut self, index: u32, statement: u32) {
        if self.slots.contains_key(&index) {
            return;
        }
        let IrExpr::Variable { ty, .. } = *self.ir.expr(statement) else {
            return;
        };
        let slot_ty = slot_type(self.ir, statement, ty);
        let slot = self
            .frame
            .enter(super::frame_map::FrameKey::CallOperand(index), slot_ty);
        self.slots.insert(index, (slot, slot_ty));
    }

    /// The stub owns its parameters' slots in parameter order: a supplied operand stored before
    /// the frame opens takes its slot after those of the omitted parameters ahead of it.
    fn reserve_defaulted_slots_before(&mut self, operand: u32) {
        let pending = std::mem::take(&mut self.copied_frames.default_slots);
        let (before, after): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|&(index, _)| index < operand);
        for (index, statement) in before {
            self.reserve_defaulted_parameter_slot(index, statement);
        }
        self.copied_frames.default_slots = after;
    }

    /// kotlinc's `genOrGetLocal` passes an inline call a plain local argument as that local's own
    /// slot, unless `shouldPutGeneralValue` holds: the parameter's JVM type and the local's
    /// disagree on being primitive (an `Int`, or an `Int`-backed value class, passed as `T`).
    /// Common lowering marks such a binding as an inline local operand with its declared parameter
    /// type; when the two representations agree, the binding names the local's slot and stores
    /// nothing.
    fn shares_local_operand(
        &mut self,
        declaration: ExprId,
        index: u32,
        initializer: Option<ExprId>,
    ) -> bool {
        if !self.ir.is_inline_local_operand(declaration) {
            return false;
        }
        let Some(parameter) = self.ir.inline_declared_type(declaration) else {
            return false;
        };
        let Some(IrExpr::GetValue(source)) = initializer.map(|value| self.ir.expr(value)) else {
            return false;
        };
        let source = *source;
        if self.unassigned_values.contains(&source) {
            return false;
        }
        let Some(&(slot, source_ty)) = self.slots.get(&source) else {
            return false;
        };
        let primitive = |ty: Ty| ty.scalar_value_repr().is_some();
        if primitive(ir_ty_to_jvm(&stored_value_ty(parameter))) != primitive(source_ty) {
            return false;
        }
        self.slots.insert(index, (slot, source_ty));
        true
    }

    /// kotlinc's `JvmOptimizationLowering` removes an `IR_TEMPORARY_VARIABLE` initialized from an
    /// immutable binding, so an elvis over such a read holds no slot and stores nothing while its
    /// right side runs. Common IR (and a serialized KLIB body) still declares the temporary: it
    /// names the binding's own slot here.
    fn shares_stable_elvis_operand(
        &mut self,
        declaration: ExprId,
        index: u32,
        initializer: Option<ExprId>,
    ) -> bool {
        if !self.ir.elvis_temporaries.contains_key(&declaration) {
            return false;
        }
        let Some(initializer) = initializer.filter(|&value| {
            self.ir.binding_read_stability.get(&value)
                == Some(&krusty::ir::IrBindingStability::Stable)
        }) else {
            return false;
        };
        let IrExpr::GetValue(source) = *self.ir.expr(initializer) else {
            return false;
        };
        if self.unassigned_values.contains(&source) {
            return false;
        }
        let Some(&(slot, source_ty)) = self.slots.get(&source) else {
            return false;
        };
        self.slots.insert(index, (slot, source_ty));
        true
    }

    /// Whether `declaration` is an inline lambda's receiver bound to a plain local of a value
    /// class. kotlinc passes the local's own slot for the generic parameter and stores it into
    /// the receiver through the coercion the inliner erases, so the load carries no line of its
    /// own: the line starts at the store.
    fn loads_value_class_local_receiver(&self, declaration: ExprId, initializer: ExprId) -> bool {
        let IrExpr::Variable { ty, .. } = *self.ir.expr(declaration) else {
            return false;
        };
        // A value class over a reference is typed by its carrier here; the checked type of the
        // initializer still names the class.
        let is_value_class = |ty: Ty| {
            !ty.is_nullable()
                && (ty.is_unsigned_array()
                    || ty
                        .obj_internal()
                        .is_some_and(|name| self.ir.is_value_class_name(name)))
        };
        matches!(
            self.ir.debug_local_provenance(declaration),
            Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaReceiver { .. })
        ) && (is_value_class(ty)
            || self
                .ir
                .logical_type(initializer)
                .is_some_and(|logical| is_value_class(logical.canonical_semantic())))
            && self.plain_local_operand(initializer)
    }

    /// [`Self::loads_value_class_local_receiver`] for the receiver variable `declaration`.
    pub(super) fn receiver_stores_value_class_local(&self, declaration: ExprId) -> bool {
        matches!(
            *self.ir.expr(declaration),
            IrExpr::Variable { init: Some(initializer), .. }
                if self.loads_value_class_local_receiver(declaration, initializer)
        )
    }

    /// kotlinc gives a receiver that a block reads more than once its slot before the temporaries
    /// its operand allocates (a vararg array, say), when that operand asserts an extension
    /// receiver not null. Record which of `stmts`' operand bindings that applies to, so
    /// [`Self::emit_local_variable`] reserves their slots ahead of the operand.
    pub(super) fn reserve_receivers_read_twice(&mut self, stmts: &[u32], value: Option<u32>) {
        for (position, &statement) in stmts.iter().enumerate() {
            let IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } = self.ir.expr(statement)
            else {
                continue;
            };
            if !self.ir.call_operand_bindings.contains(&statement)
                || !self.operand_runs_extension_receiver_assertion(*init)
            {
                continue;
            }
            let later = stmts[position + 1..].iter().copied().chain(value);
            if krusty::ir::count_value_reads(self.ir, later, *index) > 1 {
                self.receivers_reserved_ahead.insert(statement);
            }
        }
    }

    /// The slot a default lambda's parameter shares with the operand it stores again inside the
    /// lambda's frame: kotlinc loads and stores the one local (`aload_2; astore_2`), the frame
    /// naming it. The declaration reads exactly the value whose slot it takes.
    fn default_lambda_parameter_slot(
        &self,
        declaration: ExprId,
        initializer: Option<ExprId>,
        slot_ty: Ty,
    ) -> Option<u16> {
        if !matches!(
            self.ir.debug_local_provenance(declaration),
            Some(IrDebugLocalProvenance::DefaultLambdaParameter { .. })
        ) {
            return None;
        }
        let IrExpr::GetValue(stored) = self.ir.expr(initializer?) else {
            return None;
        };
        self.slots
            .get(stored)
            .filter(|(_, existing)| *existing == slot_ty)
            .map(|(slot, _)| *slot)
    }

    pub(super) fn emit_local_variable(
        &mut self,
        declaration: ExprId,
        index: u32,
        semantic_ty: Ty,
        initializer: Option<ExprId>,
        named: bool,
        code: &mut CodeBuilder,
    ) {
        let before = self.operand_lines.discarded_values.enter_initializer();
        self.emit_local_variable_body(declaration, index, semantic_ty, initializer, named, code);
        self.operand_lines
            .discarded_values
            .leave_initializer(index, named, before);
    }

    fn emit_local_variable_body(
        &mut self,
        declaration: ExprId,
        index: u32,
        semantic_ty: Ty,
        initializer: Option<ExprId>,
        named: bool,
        code: &mut CodeBuilder,
    ) {
        self.record_suspension_result_temporary(index, named, initializer);
        // The checked value is the initializer itself, or the same value under the declared
        // type's coercion.
        self.declared_assertion = initializer.and_then(|initializer| {
            let checked = match self.ir.expr(initializer) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                _ => initializer,
            };
            matches!(
                self.ir.expr(checked),
                IrExpr::NotNullAssert {
                    check: krusty::ir::NullCheck::Source,
                    ..
                }
            )
            .then_some(checked)
        });
        if self.ir.safe_cast_temporaries.contains(&declaration) {
            self.safe_cast_locals.insert(index);
        }
        // A guard receiver's declaration ends here however it is emitted, so the guard state is
        // taken before an operand binding that shares its local returns.
        let guard = self
            .guard_receiver_declaration
            .take()
            .filter(|&(receiver, _)| receiver == declaration)
            .map(|(_, guard)| guard);
        if self.shares_local_operand(declaration, index, initializer)
            || self.shares_stable_elvis_operand(declaration, index, initializer)
        {
            return;
        }
        // A mutable captured local's initializer yields its cell: a new one, or the one an
        // enclosing class's capture field stores. The source type remains semantic, while the local
        // slot stores the backend's holder.
        let slot_ty = initializer
            .filter(|initializer| self.ir.shared_cell_element(*initializer).is_some())
            .map(|initializer| self.value_ty(initializer))
            // A local declaration always owns a value slot. Semantic Unit is the singleton here;
            // only a callable control-flow return uses the JVM void representation.
            .or_else(|| {
                initializer
                    .and_then(|initializer| self.safe_cast_uncast_operand(declaration, initializer))
                    .map(|uncast| self.value_ty(uncast))
            })
            .or_else(|| {
                initializer
                    .and_then(|initializer| self.safe_cast_override_slot(declaration, initializer))
            })
            .unwrap_or_else(|| slot_type(self.ir, declaration, semantic_ty));

        if guard.is_some_and(|guard| {
            self.reuse_stable_guard_receiver(guard, index, initializer, slot_ty)
        }) {
            return;
        }

        // The synthetic zero on an inline-return result exists for common-IR definite assignment;
        // it is not a JVM store. Keep the semantic slot binding now so it survives the loop body's
        // scope restore, but defer occupying the physical frame slot until the first real store.
        // Locals inside the returned operand can then reuse this slot exactly as kotlinc does.
        if self.open_inline_return_frame(declaration, index, slot_ty) {
            let slot = self
                .frame
                .enter_deferred(super::frame_map::FrameKey::Value(index), slot_ty);
            self.slots.insert(index, (slot, slot_ty));
            self.unassigned_values.insert(index);
            return;
        }

        // A spilled local is declared twice with the same value identity. Reuse its slot when the
        // verifier types agree, or when both are references; never alias differing primitives.
        let is_reference =
            |ty: Ty| matches!(ty.kind(), TyKind::STRING | TyKind::Obj(..)) || ty.is_array();
        let reused = self
            .slots
            .get(&index)
            .copied()
            .filter(|(_, existing)| {
                *existing == slot_ty || (is_reference(*existing) && is_reference(slot_ty))
            })
            .map(|(slot, _)| slot)
            .or_else(|| self.default_lambda_parameter_slot(declaration, initializer, slot_ty));
        // Reserve source declarations and argument-order holders before evaluating the initializer.
        // kotlinc's frame does the same, so an initializer's temporary occupies the next slot
        // rather than the variable's. An expanded callable's formal binding instead starts after
        // its operand is evaluated. A pending argument-order holder has no semantic binding until
        // its store, so initialization still sees the previous value map.
        let holds_operand = self.ir.call_operand_bindings.contains(&declaration);
        let holds_evaluation = self.ir.argument_evaluation_bindings.contains(&declaration)
            || self.receivers_reserved_ahead.contains(&declaration);
        // The receiver temporary of a folded safe-call chain (`a?.b?.c`) is also delayed: the chain
        // folding declares the inner receiver's temporary first and keeps it until the chain
        // ends, so this one takes the slot above it.
        let chained_receiver = self.is_chained_receiver(index);
        let is_elvis_temporary = self.ir.elvis_temporaries.contains_key(&declaration);
        let over_safe_call = initializer.is_some_and(|initializer| {
            matches!(
                self.ir.expr(initializer),
                IrExpr::Block { value: Some(guard), .. } if self.ir.null_guards.contains(guard)
            )
        });
        // The later link of an elvis chain keeps no temporary for its safe-call value while the
        // call is evaluated.
        let delayed_chain_link =
            over_safe_call && is_elvis_temporary && self.is_elvis_chain_link_temporary(declaration);
        let enter_slot = |emitter: &mut Self| {
            if holds_operand {
                emitter
                    .frame
                    .enter(super::frame_map::FrameKey::CallOperand(index), slot_ty)
            } else if is_elvis_temporary && !over_safe_call {
                let slot = emitter
                    .frame
                    .enter_without_peak(super::frame_map::FrameKey::Value(index), slot_ty);
                emitter.slots.insert(index, (slot, slot_ty));
                emitter.unassigned_values.insert(index);
                slot
            } else {
                emitter.enter_unassigned_value(index, slot_ty, false)
            }
        };
        let spliced_lambda = initializer
            .and_then(|value| self.copied_local_follows_spliced_lambda(declaration, value));
        let after_initializer = spliced_lambda.is_some();
        let above_lambda =
            spliced_lambda.is_some_and(|lambda| !self.spliced_lambda_offers_slot(lambda, slot_ty));
        let entered = reused.or_else(|| {
            (!chained_receiver
                && !delayed_chain_link
                && !after_initializer
                && (!holds_operand || holds_evaluation))
                .then(|| enter_slot(self))
        });

        if let Some(cell) = initializer.and_then(|value| self.stored_shared_cell(value)) {
            let slot = entered
                .unwrap_or_else(|| self.enter_unassigned_value(index, slot_ty, holds_operand));
            self.unassigned_values.remove(&index);
            self.slots.insert(index, (slot, slot_ty));
            self.emit_shared_cell_declaration(declaration, slot, cell, code);
            return;
        }

        let slot = if let Some(initializer) = initializer {
            // The fold declares an elvis's or a safe call's temporary inside its first branch's
            // null-test condition, so kotlinc evaluates the left value with `isInsideCondition`
            // set: an inline call in it restores the line at once, rather than leaving the next
            // mark to do it.
            // An elvis over a safe call shares that call's null test and declares no temporary of
            // its own.
            let inside_condition = guard.is_some() || is_elvis_temporary && !over_safe_call;
            let materialize = |emitter: &mut Self, code: &mut CodeBuilder| {
                emitter.materialize_initializer(
                    declaration,
                    initializer,
                    named,
                    semantic_ty,
                    slot_ty,
                    code,
                );
            };
            if over_safe_call && (chained_receiver || is_elvis_temporary) && !delayed_chain_link {
                if let IrExpr::Block {
                    value: Some(guard), ..
                } = self.ir.expr(initializer)
                {
                    self.safe_call_chains
                        .hold_selector_result(*guard, index, slot_ty);
                }
            }
            let enclosing_peak = above_lambda.then(|| self.frame.begin_peak());
            if inside_condition {
                self.in_condition(|emitter| materialize(emitter, code));
            } else if over_safe_call && is_elvis_temporary {
                let outer = std::mem::replace(&mut self.inside_folded_elvis_safe_call, true);
                materialize(self, code);
                self.inside_folded_elvis_safe_call = outer;
            } else {
                let ahead = self.receivers_reserved_ahead.contains(&declaration);
                self.receivers_ahead_evaluating += u32::from(ahead);
                materialize(self, code);
                self.receivers_ahead_evaluating -= u32::from(ahead);
            }
            if let Some(enclosing) = enclosing_peak {
                let reached = self.frame.end_peak(enclosing);
                self.frame.reserve_through(reached);
            }
            if chained_receiver && entered.is_none() {
                // The previous links occupy their slots again, until this block leaves them.
                let mut links = Vec::new();
                self.chained_receiver_links(initializer, &mut links);
                for (link, ty) in links {
                    self.frame
                        .enter(super::frame_map::FrameKey::Value(link), ty);
                }
            }
            if entered.is_none() && holds_operand {
                self.reserve_defaulted_slots_before(index);
            }
            let slot = entered
                .unwrap_or_else(|| self.enter_unassigned_value(index, slot_ty, holds_operand));
            self.unassigned_values.remove(&index);
            store(slot_ty, slot, code);
            // The inliner stores a call's operand itself, and the transformer restores a suspend
            // lambda's parameter itself: neither leaves the label `visitVariable` writes after a
            // source declaration's store.
            if !holds_operand && !self.suspend_lambda_parameter_reads.contains(&declaration) {
                code.mark_unnamed_label();
            }
            self.mark_suspend_lambda_parameter_read(declaration, code);
            slot
        } else {
            self.unassigned_values.insert(index);
            entered.unwrap_or_else(|| self.enter_unassigned_value(index, slot_ty, holds_operand))
        };
        self.slots.insert(index, (slot, slot_ty));
        // A `lateinit` declaration emits no store, but its lexical debug lifetime still starts here.
        self.open_declared_local(declaration, slot, slot_ty, code);
    }

    /// The caller's lambda that the initializer of `declaration`, a local of a copied inline body,
    /// runs spliced. Such a local is stored after the lambda's locals are laid out, so it takes its
    /// slot after the initializer instead of reserving it ahead.
    fn copied_local_follows_spliced_lambda(
        &self,
        declaration: ExprId,
        value: ExprId,
    ) -> Option<FunId> {
        self.ir.inline_copy_provenance(declaration)?;
        self.spliced_lambda_run_by(value)
    }

    /// The first spliced lambda that evaluating `expression` enters outside any inline function's
    /// frame, which lays out its own locals above the ones already declared.
    fn spliced_lambda_run_by(&self, expression: ExprId) -> Option<FunId> {
        if let IrExpr::Block { stmts, .. } = self.ir.expr(expression) {
            if let Some(lambda) = spliced_lambda_implementation(self.ir, stmts) {
                return Some(lambda);
            }
            if self.opens_function_frame(expression) {
                return None;
            }
        }
        let mut found = None;
        krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
            found = found.or_else(|| self.spliced_lambda_run_by(child));
        });
        found
    }

    /// Whether the local takes the first slot of `lambda`'s frame. kotlinc's inliner renumbers the
    /// copied body's locals and the lambda's in one table keyed by index and width, in which a
    /// lambda that captures lays its own locals past its captured values: the two meet only when
    /// the lambda captures nothing and its first local is as wide as this one. That first local is
    /// its first parameter, or else its frame marker.
    fn spliced_lambda_offers_slot(&self, lambda: FunId, local: Ty) -> bool {
        let implementation = &self.ir.functions[lambda as usize];
        let own_from = self
            .ir
            .lambda_own_params_from
            .get(&lambda)
            .copied()
            .unwrap_or(0) as usize;
        let captures =
            own_from > 0 || implementation.dispatch_receiver.is_some() && !implementation.is_static;
        let first = implementation
            .params
            .get(own_from)
            .map_or(1, |&parameter| slot_words(parameter));
        !captures && first == slot_words(local)
    }

    /// The receiver temporaries a folded safe call's `initializer` declares, the chain's previous
    /// links, innermost first. kotlinc keeps them live until the chain ends although their blocks
    /// have closed.
    fn chained_receiver_links(&self, initializer: ExprId, links: &mut Vec<(u32, Ty)>) {
        match self.ir.expr(initializer) {
            IrExpr::TypeOp { arg, .. } => self.chained_receiver_links(*arg, links),
            IrExpr::Block { stmts, .. } => {
                let Some(&declaration) = stmts.first() else {
                    return;
                };
                let IrExpr::Variable {
                    index,
                    ty,
                    init: Some(init),
                    ..
                } = *self.ir.expr(declaration)
                else {
                    return;
                };
                if self.is_chained_receiver(index) {
                    self.chained_receiver_links(init, links);
                }
                if !self.safe_call_chains.is_reused_receiver(index) {
                    links.push((index, slot_type(self.ir, declaration, ty)));
                }
            }
            _ => {}
        }
    }

    /// Whether `index` is the temporary of a later link of an elvis chain: kotlinc's fold appends
    /// that link's branches to the chain's `when` and keeps no temporary for its safe-call value.
    fn is_elvis_chain_link_temporary(&self, declaration: ExprId) -> bool {
        self.safe_call_chains
            .elvis_chain_links(|| {
                let mut temporaries = HashSet::default();
                for expression in 0..self.ir.exprs.len() as u32 {
                    let IrExpr::Block {
                        stmts,
                        value: Some(value),
                    } = self.ir.expr(expression)
                    else {
                        continue;
                    };
                    if !self.ir.whens.elvis_chain_links.contains(value) {
                        continue;
                    }
                    temporaries.extend(stmts.first().copied());
                }
                temporaries
            })
            .contains(&declaration)
    }

    /// Whether `index` is the receiver temporary of a later link of a folded safe-call chain.
    fn is_chained_receiver(&self, index: u32) -> bool {
        self.safe_call_chains.is_chained_receiver(index)
    }

    /// The holders of one inline lambda invocation's operands, which start `statements`; returns
    /// how many it bound. kotlinc's inliner finds every operand on the stack at the `invoke` and
    /// stores them last first, each into the next free slot, and the lambda's locals open once all
    /// are stored. A holder that is not a plain stored value is bound on its own.
    pub(super) fn emit_invocation_operand_bindings(
        &mut self,
        statements: &[ExprId],
        code: &mut CodeBuilder,
    ) -> usize {
        let operands: Vec<(ExprId, u32, Ty, ExprId, bool)> = statements
            .iter()
            .map_while(|&declaration| {
                if !self.ir.invocation_operand_bindings.contains(&declaration) {
                    return None;
                }
                let IrExpr::Variable {
                    index,
                    ty,
                    init: Some(initializer),
                    named,
                } = *self.ir.expr(declaration)
                else {
                    return None;
                };
                let plain = !self.slots.contains_key(&index)
                    && !matches!(self.ir.expr(initializer), IrExpr::RefNew { .. })
                    && self.stored_shared_cell(initializer).is_none();
                plain.then_some((declaration, index, ty, initializer, named))
            })
            .collect();
        // An operand that clears the stack (a `try`, a jump out of an enclosing loop, a suspension)
        // cannot run above the operands before it; such an invocation binds each operand in turn.
        let clears_prefix = operands
            .iter()
            .skip(1)
            .any(|&(_, _, _, initializer, _)| self.spills_operand_prefix(initializer));
        if operands.len() < 2 || clears_prefix {
            return 0;
        }
        let mut stored = Vec::with_capacity(operands.len());
        for &(declaration, index, semantic_ty, initializer, named) in &operands {
            self.record_suspension_result_temporary(index, named, Some(initializer));
            // The body's own table restates a line before this operand, and the inliner copies it.
            if !stored.is_empty() {
                if let Some(frame) = self
                    .ir
                    .external_frame_lines
                    .get(&declaration)
                    .filter(|frame| frame.restate)
                    .cloned()
                {
                    let line = self.map_external_frame_line(&frame);
                    code.inlined_line(u16::try_from(line).unwrap_or(u16::MAX));
                }
            }
            let slot_ty = slot_type(self.ir, declaration, semantic_ty);
            let pending =
                self.emit_initializer_value(declaration, initializer, named, slot_ty, false, code);
            stored.push((pending, index, semantic_ty, slot_ty));
        }
        // The stack holds every operand as its producer left it; each is narrowed to its slot as
        // it reaches the top, last first.
        let mut declarations = Vec::with_capacity(stored.len());
        for (pending, index, semantic_ty, slot_ty) in stored.into_iter().rev() {
            let declaration = pending.declaration;
            self.narrow_initializer(pending, semantic_ty, slot_ty, code);
            let slot = self.enter_unassigned_value(index, slot_ty, true);
            self.unassigned_values.remove(&index);
            store(slot_ty, slot, code);
            self.mark_suspend_lambda_parameter_read(declaration, code);
            self.slots.insert(index, (slot, slot_ty));
            declarations.push((declaration, index, slot_ty));
        }
        let stored: Vec<_> = declarations.into_iter().rev().collect();
        for &(declaration, index, slot_ty) in &stored {
            let slot = self.slots[&index].0;
            self.open_declared_local(declaration, slot, slot_ty, code);
        }
        operands.len()
    }

    /// Leave `declaration`'s `initializer` on the stack as the slot type `slot_ty`, with the
    /// declaration's line marked as kotlinc's `visitVariable` marks it.
    fn materialize_initializer(
        &mut self,
        declaration: ExprId,
        initializer: ExprId,
        named: bool,
        semantic_ty: Ty,
        slot_ty: Ty,
        code: &mut CodeBuilder,
    ) {
        let pending = if self.copied_operand_binding == Some(declaration) {
            self.emit_initializer_value(declaration, initializer, named, slot_ty, true, code)
        } else {
            self.marking_boxed_operand(initializer, |emitter| {
                emitter.emit_initializer_value(declaration, initializer, named, slot_ty, true, code)
            })
        };
        self.narrow_initializer(pending, semantic_ty, slot_ty, code);
    }

    /// Push `initializer`'s value as its producer leaves it, before the slot's narrowing.
    fn emit_initializer_value(
        &mut self,
        declaration: ExprId,
        initializer: ExprId,
        named: bool,
        slot_ty: Ty,
        defer_coercion: bool,
        code: &mut CodeBuilder,
    ) -> PendingInitializer {
        // A declaration without a source initializer holds the parser's zero placeholder. kotlinc's
        // `visitVariable` marks such a declaration before it pushes the default value.
        let default_value = is_deferred_zero(self.ir, declaration, initializer);
        self.note_bound_continuation(declaration, initializer);
        if default_value {
            self.mark_declared_initializer_line(declaration, initializer, code);
        }
        let adaptation =
            if emit_deferred_zero(self.ir, declaration, initializer, slot_ty, code, self.cw) {
                PendingInitializerAdaptation::Slot(slot_ty)
            } else {
                // Only a source declaration runs kotlinc's `visitVariable` line restoration.
                // Call-operand holders and backend suspension temps are unnamed even when a
                // later migration changes which lowering pass creates them.
                if named {
                    let previous = self.enter_declared_initializer(initializer);
                    let declared_try = matches!(self.ir.expr(initializer), IrExpr::Try { .. })
                        .then_some(initializer);
                    let outer_try = std::mem::replace(&mut self.declared_try, declared_try);
                    let declared_block = matches!(self.ir.expr(initializer), IrExpr::Block { .. })
                        .then_some(initializer);
                    let outer_block = std::mem::replace(&mut self.declared_block, declared_block);
                    // kotlinc's `visitVariable` materializes a generic result or coerced `Unit`
                    // at the slot after it marks the initializer's line, so an inlined call's
                    // erased result or `Unit.INSTANCE` is realized after the initializer line and
                    // before the declaration line.
                    let adaptation = match self.erased_scalar_result(initializer) {
                        Some((call, slot)) => {
                            self.emit_deferred_coercion(initializer, call, code);
                            PendingInitializerAdaptation::Slot(slot)
                        }
                        None => match self.deferred_unit_initializer_effect(initializer, slot_ty) {
                            Some(effect) => {
                                self.emit_discarding(effect, code);
                                PendingInitializerAdaptation::Slot(if code.is_dead() {
                                    slot_ty
                                } else {
                                    Ty::Unit
                                })
                            }
                            None => match self.conditional_distributing_to(initializer, slot_ty) {
                                // The conditional's branches convert to the declared type where they
                                // produce the value, so the slot takes it as it is.
                                Some(conditional) => {
                                    self.branch_casts.insert(conditional, slot_ty);
                                    let produced = self.emit_consumed_operand(initializer, code);
                                    PendingInitializerAdaptation::Slot(
                                        if self.branch_casts.remove(&conditional).is_none() {
                                            slot_ty
                                        } else {
                                            produced
                                        },
                                    )
                                }
                                None => 'plain: {
                                    // A smart cast is kotlinc's implicit cast, which the slot's
                                    // store materializes at its own declared type.
                                    if slot_ty.is_reference()
                                        && !krusty::jvm::names::same_type_descriptor(
                                            self.value_ty(initializer),
                                            slot_ty,
                                        )
                                    {
                                        if let Some(uncast) =
                                            self.uncast_for_declared_consumer(initializer)
                                        {
                                            break 'plain PendingInitializerAdaptation::Slot(
                                                self.emit_consumed_operand(uncast, code),
                                            );
                                        }
                                    }
                                    let value_class_receiver = self
                                        .loads_value_class_local_receiver(declaration, initializer);
                                    let saved = self.operand_lines.suppress_unsigned_local_line;
                                    self.operand_lines.suppress_unsigned_local_line |=
                                        value_class_receiver
                                            || self
                                                .operand_lines
                                                .value_class_receiver_line
                                                .is_some_and(|(owner, ..)| owner == declaration);
                                    let adaptation = match self
                                        .reference_slot_operand(initializer, slot_ty)
                                        .filter(|&uncast| {
                                            self.conditional_distributing_to(uncast, slot_ty)
                                                .is_none()
                                        }) {
                                        Some(uncast) => PendingInitializerAdaptation::Slot(
                                            self.emit_consumed_operand(uncast, code),
                                        ),
                                        None => self.emit_initializer_operand(
                                            initializer,
                                            slot_ty,
                                            defer_coercion,
                                            code,
                                        ),
                                    };
                                    self.operand_lines.suppress_unsigned_local_line = saved;
                                    if let Some((_, block, line)) = self
                                        .operand_lines
                                        .value_class_receiver_line
                                        .take_if(|(owner, ..)| *owner == declaration)
                                    {
                                        self.mark_expression_line(block, line, code);
                                        self.operand_lines.receiver_line_written =
                                            Some(declaration);
                                    }
                                    adaptation
                                }
                            },
                        },
                    };
                    self.declared_try = outer_try;
                    self.declared_block = outer_block;
                    self.leave_declared_initializer(previous);
                    adaptation
                } else if self.ir.destructuring_containers.contains(&declaration) {
                    // kotlinc declares the `<destruct>` container as a variable, so a `try`
                    // initializer's result reload returns to the declaration's line.
                    let declared_try = matches!(self.ir.expr(initializer), IrExpr::Try { .. })
                        .then_some(initializer);
                    let outer_try = std::mem::replace(&mut self.declared_try, declared_try);
                    let adaptation =
                        self.emit_initializer_operand(initializer, slot_ty, defer_coercion, code);
                    self.declared_try = outer_try;
                    adaptation
                } else if let Some((holder, elem, _)) = shared_cell_snapshot(self.ir, declaration) {
                    PendingInitializerAdaptation::Slot(
                        self.emit_shared_cell_read(holder, elem, false, code),
                    )
                } else if let Some(uncast) = self
                    .erased_slot_smart_cast_operand(declaration, initializer, slot_ty)
                    .or_else(|| self.safe_cast_uncast_operand(declaration, initializer))
                {
                    PendingInitializerAdaptation::Slot(self.emit_consumed_operand(uncast, code))
                } else if let Some(slot) = self.safe_cast_override_slot(declaration, initializer) {
                    self.erased_results.insert(initializer);
                    self.emit_value(initializer, code);
                    self.erased_results.remove(&initializer);
                    PendingInitializerAdaptation::Slot(slot)
                } else {
                    // An unnamed holder of a plain local argument is kotlinc's `genOrGetLocal`: the
                    // local is loaded with no line, and the call's line starts at the store of
                    // the parameter it feeds.
                    let plain_local =
                        std::mem::take(&mut self.operand_lines.binds_external_operand)
                            && self.plain_local_operand(initializer);
                    let saved = self.operand_lines.suppress_unsigned_local_line;
                    self.operand_lines.suppress_unsigned_local_line |= plain_local;
                    let adaptation = self.emit_initializer_operand(
                        initializer,
                        slot_ty,
                        defer_coercion && !plain_local,
                        code,
                    );
                    self.operand_lines.suppress_unsigned_local_line = saved;
                    adaptation
                }
            };
        PendingInitializer {
            declaration,
            initializer,
            named,
            adaptation,
            default_value,
        }
    }

    /// kotlinc's `visitVariable`: once the value is on the stack it marks the initializer's
    /// start, narrows the value to the slot (`checkcast` of an erased result), and marks the
    /// declaration before the store. A same-module inline call's operand is stored into its
    /// parameter slot as kotlinc's `genValueAndPut` does, with no line of the declaration's.
    /// An omitted parameter's default is the callee's `$default` stub assigning the parameter:
    /// its line is marked ahead of the value only, never again at the store.
    fn narrow_initializer(
        &mut self,
        pending: PendingInitializer,
        semantic_ty: Ty,
        slot_ty: Ty,
        code: &mut CodeBuilder,
    ) {
        let PendingInitializer {
            declaration,
            initializer,
            named,
            adaptation,
            default_value,
        } = pending;
        let marks_line = self.copied_operand_binding != Some(declaration)
            && !default_value
            && !is_defaulted_parameter(self.ir, declaration);
        // A call line still pending for this store, for an initializer that took another path.
        if let Some((_, block, line)) = self
            .operand_lines
            .value_class_receiver_line
            .take_if(|(owner, ..)| *owner == declaration)
        {
            self.mark_expression_line(block, line, code);
            self.operand_lines.receiver_line_written = Some(declaration);
        }
        let receiver_line_written =
            self.operand_lines.receiver_line_written.take() == Some(declaration);
        if marks_line && !receiver_line_written {
            // A chained external inline call's receiver load starts on the call line. The
            // declaration's initializer mark repeats that line after the inline frame closes.
            if let Some(line) = named
                .then(|| self.chained_inline_receiver_result_line(initializer))
                .flatten()
            {
                self.mark_expression_line(initializer, line, code);
            } else if let Some(answer) = self.folded_safe_call_answer(initializer) {
                // The folded comparison's initializer starts at the chain's innermost selector.
                self.write_start_site(answer, crate::line_numbers::visit_folded_answer, code);
            } else {
                self.mark_initializer_start(initializer, code);
            }
        }
        match adaptation {
            PendingInitializerAdaptation::Slot(source) => {
                let semantic = self.ir.logical_type(initializer).unwrap_or(source);
                self.adapt_physical_operand(source, semantic, Some(semantic_ty), slot_ty, code);
                self.coerce_invoke_parameter(declaration, source, semantic_ty, slot_ty, code);
            }
            PendingInitializerAdaptation::ImplicitCoercion {
                arg,
                type_operand,
                physical_arg,
            } => {
                self.emit_implicit_coercion(arg, type_operand, physical_arg, code);
                let coerced = self.value_ty(initializer);
                let semantic = self.ir.logical_type(initializer).unwrap_or(coerced);
                self.adapt_physical_operand(coerced, semantic, Some(semantic_ty), slot_ty, code);
                self.cast_asserted_array(initializer, coerced, slot_ty, code);
                self.coerce_invoke_parameter(declaration, coerced, semantic_ty, slot_ty, code);
            }
            PendingInitializerAdaptation::Boxed {
                conditional,
                value_class,
            } => {
                self.mark_initializer_start(conditional, code);
                let value_class = Ty::obj_name(value_class);
                super::emit_box_impl(self.ir, self.cw, &value_class, code);
            }
        }
        if marks_line && !receiver_line_written {
            self.mark_declaration_line(declaration, code);
        }
    }

    /// The `null` a safe call's comparison folded into its guard replaced, when `initializer` is
    /// that guard: the chain's innermost selector, whose line kotlinc's initializer mark takes.
    fn folded_safe_call_answer(&self, initializer: ExprId) -> Option<ExprId> {
        match self.ir.expr(initializer) {
            IrExpr::When {
                origin: krusty::ir::IrWhenOrigin::SafeCallEquality { .. },
                ..
            } => self
                .safe_call_chains
                .folded_answer_lines
                .get(&initializer)
                .copied(),
            // The links of a chain nest: the comparison folds into the innermost guard.
            IrExpr::When { branches, .. } => branches
                .iter()
                .find_map(|(_, result)| self.folded_safe_call_answer(*result)),
            IrExpr::Block {
                value: Some(value), ..
            } => self.folded_safe_call_answer(*value),
            _ => None,
        }
    }

    /// The value beneath the smart casts of an operand an inline call hands over at an erased type:
    /// one stored into an inline type parameter's `Object` slot, or one an inlined lambda receives
    /// through `invoke`'s `Object`. kotlinc materializes a smart cast only for a consumer that needs
    /// the narrower class: `if (e is Holder) e.also { }` stores `e` uncast, and the lambda's
    /// parameter takes the cast of its own class ([`Self::coerce_invoke_parameter`]).
    fn erased_slot_smart_cast_operand(
        &self,
        declaration: ExprId,
        initializer: ExprId,
        slot_ty: Ty,
    ) -> Option<ExprId> {
        let erased_parameter = self
            .ir
            .inline_declared_type(declaration)
            .is_some_and(|declared| declared.non_null().is_ty_param())
            && slot_ty
                .obj_internal()
                .is_some_and(krusty::jvm::jvm_class_map::is_jvm_erased_top);
        if !erased_parameter && !self.is_invoke_parameter(declaration) {
            return None;
        }
        self.consumed_implicit_cast_operand(initializer)
            .or_else(|| {
                let active = self.safe_call_chains.active_safe_call_selector.as_ref()?;
                if !matches!(
                    self.ir.expr(active.expression),
                    IrExpr::Block { stmts, .. } if stmts.contains(&declaration)
                ) || !slot_ty.is_reference()
                {
                    return None;
                }
                // The selector's copied reference parameter keeps the guarded wrapper. Its
                // typed read can unbox it later, without a fresh box at argument binding.
                let local = active.non_null_local?;
                let operand = self.smart_cast_box(initializer)?;
                let scalar = ir_ty_to_jvm(&self.value_ty(initializer));
                (matches!(self.ir.expr(operand), IrExpr::GetValue(index) if *index == local)
                    && self.value_ty(operand).unboxed_primitive() == Some(scalar))
                .then_some(operand)
            })
    }

    /// The array beneath the smart casts of a value stored as `Object[]`: any reference array
    /// fills that slot, so kotlinc keeps the array as it is and casts each element it reads.
    fn widened_array_smart_cast_operand(&self, initializer: ExprId, slot_ty: Ty) -> Option<ExprId> {
        let slot = type_descriptor(ir_ty_to_jvm(&slot_ty));
        if slot != "[Ljava/lang/Object;" {
            return None;
        }
        let operand = self.consumed_implicit_cast_operand(initializer)?;
        let stored = type_descriptor(self.value_ty(operand));
        (stored == slot || is_array_widening_to_object_elements(&stored, &slot)).then_some(operand)
    }

    /// Preserve the descriptor's erased result in the synthetic operand slot up to the test.
    fn safe_cast_override_slot(&self, declaration: ExprId, initializer: ExprId) -> Option<Ty> {
        if !self.ir.safe_cast_temporaries.contains(&declaration) {
            return None;
        }
        let slot = self.erased_override_result(initializer)?;
        let value = self.value_ty(initializer);
        let semantic = self.ir.logical_type(initializer).unwrap_or(value);
        (value.is_reference()
            && !self.is_value_class_ty(&semantic)
            && self.transformed_result(initializer).is_none())
        .then_some(slot)
    }

    /// The value beneath the smart casts of a safe cast's operand, which its temporary holds. A
    /// smart cast is kotlinc's implicit cast: the safe cast stores the value uncast, tests it, and
    /// casts it only to its own target.
    fn safe_cast_uncast_operand(&self, declaration: ExprId, initializer: ExprId) -> Option<ExprId> {
        if !self.ir.safe_cast_temporaries.contains(&declaration) {
            return None;
        }
        self.consumed_implicit_cast_operand(initializer)
            .filter(|&uncast| self.value_ty(uncast).is_reference())
    }

    /// An inlined lambda's parameter, bound from the operand its body's `invoke` passes.
    fn is_invoke_parameter(&self, declaration: ExprId) -> bool {
        matches!(
            self.ir.debug_local_provenance(declaration),
            Some(
                IrDebugLocalProvenance::InlineLambdaParameter { .. }
                    | IrDebugLocalProvenance::InlineLambdaReceiver { .. }
            )
        ) && self.ir.call_operand_bindings.contains(&declaration)
    }

    /// kotlinc's inliner hands an inlined lambda's parameter over as the `Object` its `invoke`
    /// takes, and `StackValue.coerce` casts it back to the parameter's class before the store. The
    /// redundant-checkcast pass removes the cast of a value whose class is already exact, so it
    /// stays only where the value's class is not known exactly (`this`, a subclass instance). A
    /// value read at its erased type was already narrowed to the slot by the store's adaptation.
    fn coerce_invoke_parameter(
        &mut self,
        declaration: ExprId,
        source: Ty,
        semantic_ty: Ty,
        slot_ty: Ty,
        code: &mut CodeBuilder,
    ) {
        if !self.is_invoke_parameter(declaration)
            || code.is_dead()
            || self.is_value_class_ty(&semantic_ty)
            || source
                .obj_internal()
                .is_some_and(krusty::jvm::jvm_class_map::is_jvm_erased_top)
        {
            return;
        }
        if let (true, Some(internal)) = (source.is_reference(), checkcast_internal(slot_ty)) {
            let class = self.cw.class_ref(&internal);
            code.checkcast(class);
        }
    }

    /// The initializer's start and the declaration's own line, as kotlinc's `visitVariable` marks
    /// a declaration without an initializer before its default value.
    fn mark_declared_initializer_line(
        &mut self,
        declaration: ExprId,
        initializer: ExprId,
        code: &mut CodeBuilder,
    ) {
        self.mark_expression_start(initializer, code);
        self.mark_declaration_line(declaration, code);
    }

    /// The declaration's own line, kotlinc's `declaration.markLineNumber(startOffset = true)`: the
    /// line of its source position, which for a temporary is that of the value it was built for.
    /// A declaration inside an external inline body maps through the class source map.
    fn mark_declaration_line(&mut self, declaration: ExprId, code: &mut CodeBuilder) {
        match self.ir.external_frame_lines.get(&declaration).cloned() {
            Some(frame) => {
                let line = self.map_external_frame_line(&frame);
                code.mark_line(line);
                // A line the body's table opens again at the store is copied with it, as the
                // inliner copies every entry of the body it splices.
                if let Some(store_line) = frame.store_line {
                    let restated = krusty::ir::IrExternalFrameLine {
                        line: store_line,
                        store_line: None,
                        ..frame
                    };
                    let line = self.map_external_frame_line(&restated);
                    code.inlined_line(u16::try_from(line).unwrap_or(u16::MAX));
                }
            }
            None => {
                if let Some(line) = self.ir.source_line(declaration) {
                    self.mark_expression_line(declaration, line, code);
                }
            }
        }
    }
}

impl Emitter<'_> {
    /// Emit `initializer`, deferring a top-level implicit coercion to [`Self::narrow_initializer`]
    /// so `visitVariable` marks the initializer's line ahead of boxing, unboxing, or narrowing.
    fn emit_initializer_operand(
        &mut self,
        initializer: ExprId,
        slot_ty: Ty,
        defer_coercion: bool,
        code: &mut CodeBuilder,
    ) -> PendingInitializerAdaptation {
        if let Some(array) = self.widened_array_smart_cast_operand(initializer, slot_ty) {
            return PendingInitializerAdaptation::Slot(self.emit_consumed_operand(array, code));
        }
        if defer_coercion {
            if let Some((conditional, value_class)) = self.boxed_conditional(initializer) {
                self.emit_consumed_operand(conditional, code);
                return PendingInitializerAdaptation::Boxed {
                    conditional,
                    value_class,
                };
            }
            if let Some((call, slot)) = self.erased_scalar_result(initializer) {
                self.emit_deferred_coercion(initializer, call, code);
                return PendingInitializerAdaptation::Slot(slot);
            }
            if slot_ty.is_reference() {
                if let IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = self.ir.expr(initializer)
                {
                    if self.ir.is_enhanced_value(*arg)
                        && self
                            .ir
                            .physical_type(*arg)
                            .is_some_and(|physical| ir_ty_to_jvm(&physical).is_reference())
                    {
                        self.emit_deferred_coercion(initializer, *arg, code);
                        return PendingInitializerAdaptation::Slot(self.value_ty(*arg));
                    }
                }
            }
            if let Some((arg, type_operand)) =
                self.deferrable_initializer_coercion(initializer, code.stack_height())
            {
                let physical_arg = self.emit_deferred_initializer_coercion_operand(
                    initializer,
                    arg,
                    type_operand,
                    code,
                );
                return PendingInitializerAdaptation::ImplicitCoercion {
                    arg,
                    type_operand,
                    physical_arg,
                };
            }
        }
        PendingInitializerAdaptation::Slot(self.emit_consumed_operand(initializer, code))
    }

    /// An initializer that boxes the value a source conditional joins, with that conditional and
    /// the value class whose `box-impl` it calls: kotlinc boxes the joined value in `visitVariable`, after it
    /// marks the conditional's line.
    fn boxed_conditional(&self, mut initializer: ExprId) -> Option<(ExprId, TypeName)> {
        // Neither an empty block around the box nor widening it to a supertype of the value class
        // writes an instruction.
        loop {
            initializer = match self.ir.expr(initializer) {
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() => *value,
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if ir_ty_to_jvm(type_operand).is_reference() => *arg,
                _ => break,
            };
        }
        let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = self.ir.expr(initializer)
        else {
            return None;
        };
        let Callee::Static { owner, name, .. } = &**callee else {
            return None;
        };
        let &[conditional] = args.as_slice() else {
            return None;
        };
        (name == "box-impl"
            && self.ir.source_line(initializer).is_none()
            && matches!(self.ir.expr(conditional), IrExpr::When { .. }))
        .then_some((conditional, *owner))
    }

    fn deferrable_initializer_coercion(
        &self,
        initializer: ExprId,
        stack_height: i32,
    ) -> Option<(ExprId, Ty)> {
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(initializer)
        else {
            return None;
        };
        if self.inline_coercions.is_deferred(initializer)
            || self
                .inline_result_coercion_owner(arg, stack_height)
                .is_some()
            || self.erased_results.contains(&initializer)
            || self.ir.jvm_storage_coercions.contains(&initializer)
            || self.erased_suspension_point(arg).is_some()
            || self.transformed_result(arg).is_some()
            || self
                .conditional_distributing_to(arg, ir_ty_to_jvm(&stored_value_ty(type_operand)))
                .is_some()
            || self.erased_reference_result(initializer).is_some()
            || crate::line_numbers::realizes_inlined_call(self.ir, initializer)
            || crate::line_numbers::states_line_before_operands(
                self.ir,
                self.default_call_operands,
                initializer,
            )
        {
            return None;
        }
        Some((arg, type_operand))
    }

    fn emit_deferred_initializer_coercion_operand(
        &mut self,
        coercion: ExprId,
        arg: ExprId,
        type_operand: Ty,
        code: &mut CodeBuilder,
    ) -> Ty {
        self.mark_value_expression_start(coercion, code);
        let (physical_arg, _) = self.emit_implicit_coercion_operand(arg, type_operand, code);
        if !code.is_dead() && self.operand_lines.omitted_evaluated_result_end != Some(coercion) {
            if let Some(line) = self.ir.evaluated_result_end_line(coercion) {
                self.mark_expression_line(coercion, line, code);
                code.nop();
            }
        }
        physical_arg
    }

    /// Emit `operand` for a consumer that marks its operand's line between evaluating it and
    /// converting it, as kotlinc's `visitVariable` and its cast do. The box of a value class is
    /// such a conversion, although it is a call of its own here.
    pub(super) fn marking_boxed_operand<T>(
        &mut self,
        operand: ExprId,
        emit: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let boxed = self.inserted_box(operand);
        let outer = std::mem::replace(&mut self.operand_lines.marked_box, boxed);
        let emitted = emit(self);
        self.operand_lines.marked_box = outer;
        emitted
    }

    /// The value-class box the compiler inserted around `operand`'s value.
    fn inserted_box(&self, operand: ExprId) -> Option<ExprId> {
        match self.ir.expr(operand) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if stmts.is_empty() => self.inserted_box(*value),
            IrExpr::Call { callee, args, .. }
                if matches!(callee.as_ref(), krusty::ir::Callee::Static { name, .. } if name == "box-impl")
                    && args.len() == 1 =>
            {
                Some(operand)
            }
            _ => None,
        }
    }

    /// Mark the value `call` boxes when its consumer asked for that line.
    pub(super) fn mark_boxed_operand(&mut self, call: ExprId, code: &mut CodeBuilder) {
        if self.operand_lines.marked_box == Some(call) {
            self.mark_initializer_start(call, code);
        }
    }

    /// Mark `initializer`'s start line before variable narrowing/boxing. In-place expansions mark
    /// after their operands during evaluation, so their post-evaluation narrowing mark still fires
    /// here. The store re-marks a safe-call chain's start on its innermost selector.
    pub(super) fn mark_initializer_start(&mut self, initializer: ExprId, code: &mut CodeBuilder) {
        let mut candidate = initializer;
        loop {
            let anchor = self
                .safe_call_chain_start_anchor(candidate)
                .unwrap_or(candidate);
            if let Some(line) = self.expression_start_line(anchor) {
                code.mark_line(line);
                return;
            }
            candidate = match self.ir.expr(candidate) {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                IrExpr::Call { args, .. } if self.inserted_box(candidate) == Some(candidate) => {
                    args[0]
                }
                _ => return,
            };
        }
    }

    /// A checked `Unit` value materialization (`Block { stmts: [effect], value: Some(UnitInstance) }`
    /// with a positionless singleton) initializing a named reference local. kotlinc's
    /// `visitVariable` evaluates the effect first, marks the initializer's start line, materializes
    /// `Unit.INSTANCE`, and marks the declaration's line before `astore`.
    fn deferred_unit_initializer_effect(&self, initializer: ExprId, slot_ty: Ty) -> Option<ExprId> {
        if !slot_ty.is_reference() {
            return None;
        }
        let IrExpr::Block {
            stmts,
            value: Some(unit),
        } = self.ir.expr(initializer)
        else {
            return None;
        };
        let [effect] = stmts.as_slice() else {
            return None;
        };
        if matches!(self.ir.expr(*effect), IrExpr::Variable { .. })
            || !matches!(self.ir.expr(*unit), IrExpr::UnitInstance)
            || self.ir.source_line(*unit).is_some()
            || self.ir.start_line(*unit).is_some()
            || self.ir.retains_inline_unit_line(*unit)
            || self.ir.is_inline_copy(initializer)
            || self.ir.is_inline_result_boundary(initializer)
            || self.ir.external_inline_expansions.contains(&initializer)
            || self.ir.external_frame_closes.contains_key(&initializer)
            || self.ir.inline_regions.contains(&initializer)
            || self.transformed_result(initializer).is_some()
            || self.machine_suspensions.contains_key(&initializer)
            || self.ir.evaluated_result_end_line(initializer).is_some()
            || self.unit_switch_wrapper_effect(initializer).is_some()
        {
            return None;
        }
        Some(*effect)
    }

    /// Emit `value` for a reference consumer when it ends in a read of a value held boxed: the
    /// consumer takes the box the slot holds, as kotlinc's inlined body passes the erased
    /// parameter on. Returns the slot's type, or `None` when `value` reads no boxed value.
    pub(super) fn emit_boxed_scalar_read(
        &mut self,
        value: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let read = self.boxed_scalar_value_read(value)?;
        let inserted = self.boxed_scalar_reads.insert(read);
        self.emit_value(value, code);
        let ty = self.value_ty(value);
        if inserted {
            self.boxed_scalar_reads.remove(&read);
        }
        Some(ty)
    }

    /// The read that ends `value` when it reads a value held boxed in an erased slot.
    pub(super) fn boxed_scalar_value_read(&self, value: ExprId) -> Option<ExprId> {
        let read = self.trailing_value_read(value)?;
        let IrExpr::GetValue(index) = *self.ir.expr(read) else {
            return None;
        };
        self.boxed_scalar_values
            .contains_key(&index)
            .then_some(read)
    }

    /// The primitive a read of a boxed value unboxes to, unless its consumer takes the box.
    pub(super) fn unboxed_scalar_read(&self, read: ExprId, index: u32) -> Option<Ty> {
        if self.boxed_scalar_reads.contains(&read) {
            return None;
        }
        self.boxed_scalar_values.get(&index).copied()
    }

    /// The read that produces `value`'s result, through the values of nested blocks, when it reads
    /// a local. A reference consumer of an inlined frame's boxed result takes it unchanged.
    pub(super) fn trailing_value_read(&self, value: ExprId) -> Option<ExprId> {
        match self.ir.expr(value) {
            IrExpr::GetValue(_) => Some(value),
            IrExpr::Block {
                value: Some(inner), ..
            } => self.trailing_value_read(*inner),
            _ => None,
        }
    }
}

/// How a variable's evaluated initializer is adapted to its slot after marking its start line.
enum PendingInitializerAdaptation {
    Slot(Ty),
    ImplicitCoercion {
        arg: ExprId,
        type_operand: Ty,
        physical_arg: Ty,
    },
    Boxed {
        conditional: ExprId,
        value_class: TypeName,
    },
}

/// An initializer's value on the stack as its producer left it, awaiting the narrowing to its slot.
struct PendingInitializer {
    declaration: ExprId,
    initializer: ExprId,
    named: bool,
    adaptation: PendingInitializerAdaptation,
    default_value: bool,
}

#[cfg(test)]
mod tests {
    use super::{slot_type, slot_words};
    use krusty::ir::{IrExpr, IrFile};
    use krusty::types::Ty;

    #[test]
    fn unit_and_nothing_local_declarations_occupy_reference_slots() {
        let mut ir = IrFile::default();
        let nothing_decl = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Nothing,
            init: None,
            named: true,
        });
        let unit_decl = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::Unit,
            init: None,
            named: true,
        });

        let nothing_slot = slot_type(&ir, nothing_decl, Ty::Nothing);
        assert_eq!(nothing_slot, Ty::obj("java/lang/Void"));
        assert_eq!(slot_words(nothing_slot), 1);

        let unit_slot = slot_type(&ir, unit_decl, Ty::Unit);
        assert_eq!(unit_slot, Ty::obj("kotlin/Unit"));
        assert_eq!(slot_words(unit_slot), 1);
    }
}
