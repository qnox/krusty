//! Statement-position JVM emission and operand disposal.
//!
//! Common IR keeps expression values even where Kotlin source discards them. This boundary chooses
//! the JVM statement shape, including control flow whose branches must discard independently.

use super::{bottom_values, slot_words, CodeBuilder, Emitter, IrExpr, Ty};
use krusty::{fx_hash::HashSet, ir::ExprId};

/// Signature-polymorphic invocations whose descriptor returns `void` and whose enclosing
/// expression may still require the Kotlin `Unit` instance.
#[derive(Default)]
pub(super) struct PolymorphicResults {
    invoking_void: HashSet<ExprId>,
    unit_joins: HashSet<ExprId>,
}

impl PolymorphicResults {
    pub(super) fn invokes_void(&self, expression: ExprId) -> bool {
        self.invoking_void.contains(&expression)
    }

    pub(super) fn needs_unit_value(&self, expression: ExprId) -> bool {
        self.unit_joins.contains(&expression) && !self.invokes_void(expression)
    }
}

impl Emitter<'_> {
    pub(super) fn with_void_polymorphic_result(
        &mut self,
        expression: ExprId,
        emit: impl FnOnce(&mut Self),
    ) {
        let inserted = self.polymorphic_results.invoking_void.insert(expression);
        emit(self);
        if inserted {
            self.polymorphic_results.invoking_void.remove(&expression);
        }
    }

    fn discards_copied_frame_result(&self, expression: u32) -> bool {
        matches!(
            self.ir.expr(expression),
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if self
                .discarded_copied_frame_result(expression, stmts, *value)
                .is_some()
        )
    }

    /// kotlinc splices a library inline function's body and then reads its result at the call's
    /// type, so a generic result typed as a scalar is unboxed, inside the call's frame, even when
    /// nothing consumes it.
    pub(super) fn unbox_library_inline_result(
        &mut self,
        block: u32,
        value: u32,
        code: &mut CodeBuilder,
    ) {
        if code.is_dead() || !self.ir.external_inline_expansions.contains(&block) {
            return;
        }
        let Some(result) = self
            .ir
            .logical_type(block)
            .map(|logical| super::ir_ty_to_jvm(&logical))
            .filter(|result| result.is_jvm_scalar())
        else {
            return;
        };
        let physical = self.value_ty(value);
        if physical.is_reference() {
            self.adapt_physical_operand_for(value, physical, result, code);
        }
    }

    /// Pop the `words` a discarded statement pushed, and remember the line it was dropped on.
    fn drop_pushed_value(&mut self, statement: u32, words: i32, code: &mut CodeBuilder) {
        if words > 0 {
            self.operand_lines
                .discarded_values
                .dropped(self.ir.source_line(statement));
        }
        match words {
            1 => code.pop(),
            2 => code.pop2(),
            _ => {}
        }
    }

    pub(super) fn emit_discarding(&mut self, expression: u32, code: &mut CodeBuilder) {
        let node = self.ir.expr(expression).clone();
        self.emitting(expression, |emitter| {
            emitter.emit_discarding_node(expression, &node, code);
        });
    }

    pub(super) fn emit_discarding_node(
        &mut self,
        expression: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) {
        // A discarded `Unit` is no code at all, so it marks no line either.
        // An `if` dispatching through a type switch marks its line on the switch instead.
        let active_chain = if !matches!(node, IrExpr::UnitInstance)
            && self.if_type_switch_line(expression).is_none()
        {
            // A folded chain of safe calls writes its innermost selector's line first, as when its
            // value is used.
            let active_chain = self.mark_safe_call_chain_start(expression, code);
            if crate::line_numbers::marks_line_at_start(self.ir, expression) {
                self.mark_expression_start(expression, code);
            } else if crate::line_numbers::marks_line_before_operands(
                self.ir,
                self.default_call_operands,
                expression,
            ) {
                self.mark_line_before_operands(expression, code);
            }
            active_chain
        } else {
            None
        };
        self.mark_suspend_call_line(expression, code);
        self.emit_discarding_node_body(expression, node, code);
        self.finish_safe_call_chain(active_chain);
    }

    fn emit_discarding_node_body(
        &mut self,
        expression: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) {
        if self.emit_discarded_safe_call(expression, node, code) {
            return;
        }
        if self.emit_discarded_polymorphic_call(expression, node, code) {
            return;
        }
        // An in-place delegate evaluated where its field was initialized keeps its property's
        // line even when the evaluation leaves no instruction (`Unit`): the line owns a `nop`,
        // which the redundant-nop pass removes once another instruction follows on that line.
        if self.ir.is_jvm_delegate_evaluation(expression) {
            if let Some(line) = self.ir.source_line(expression) {
                code.mark_line(line);
                code.nop();
            }
        }
        if let IrExpr::BottomValue {
            producer,
            completion,
        } = node
        {
            let baseline = code.stack_height();
            let started_live = code.can_fall_through();
            self.emit_value(*producer, code);
            self.mark_dead_bottom_completion(*producer, started_live, code);
            bottom_values::finish(
                self.cw,
                code,
                baseline,
                self.completes_bottom_value(expression) && completion.diverges_when_discarded(),
            );
            return;
        }
        // A discarded `when` is a statement: its branches discard their own values, so no branch
        // leaves a value another branch does not. A block ending in one runs as a statement block,
        // which discards that `when` the same way. A discarded `Unit` is nothing at all.
        if !self.machine_suspensions.contains_key(&expression) {
            if let Some(operand) = self.ir.negated_operand(expression) {
                self.emit_discarded_boolean_operand(operand, code);
                return;
            }
            if self.emit_discarded_short_circuit(expression, code) {
                return;
            }
            match node {
                // A copied inline body's terminal `Unit` carries its mapped closing line on a
                // `nop`, even though the value itself is not materialized.
                IrExpr::UnitInstance => {
                    if self.has_retained_mapped_inline_unit_line(expression) {
                        let owned = self.transformer_owns_method();
                        // A state machine's closing line goes on the jump its inlined frame
                        // returns by, ahead of the `nop` the return owes it.
                        let on_jump = owned
                            && self
                                .expression_start_line(expression)
                                .is_some_and(|line| code.mark_line_on_trailing_jump(line));
                        if !on_jump {
                            self.mark_expression_start(expression, code);
                        }
                        if owned {
                            self.owe_closing_nop(code);
                        } else {
                            code.nop();
                        }
                    }
                    return;
                }
                // A generic inline return specialized to Unit already stored
                // `kotlin.Unit.INSTANCE` before `finally`. The caller that discards the call
                // does not reload that slot.
                IrExpr::GetValue(index)
                    if self.inline_return_frame_result_type(*index)
                        == Some(Ty::obj("kotlin/Unit")) =>
                {
                    return;
                }
                IrExpr::When { branches, .. } => {
                    self.emit_when(expression, branches, true, code);
                    return;
                }
                // A discarded block is a statement block: its trailing read is not a value the
                // break out of an inline-return frame has to carry.
                IrExpr::Block { stmts, value } if !self.is_transformed_block(expression) => {
                    self.emit_statement_block(expression, stmts.clone(), *value, code);
                    return;
                }
                // A void signature-polymorphic result can contribute Unit to a typed try join.
                IrExpr::Try {
                    body,
                    catches,
                    finally,
                    result,
                } => {
                    let parts = super::try_emission::TryParts {
                        body: *body,
                        catches,
                        finally: *finally,
                        result: *result,
                    };
                    self.with_unit_polymorphic_results(expression, |emitter| {
                        emitter.emit_try(expression, parts, true, code);
                    });
                    return;
                }
                IrExpr::Block {
                    value: Some(value), ..
                } if matches!(self.ir.expr(*value), IrExpr::When { .. }) => {
                    self.emit(expression, code);
                    return;
                }
                // A copied inline frame owns the trailing value until its locals end. Run that
                // frame as a statement so its emitter can pop the physical result after the
                // boundary, without the coercion a consumer would need.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if self.discards_copied_frame_result(*arg) => {
                    let IrExpr::Block { stmts, value } = self.ir.expr(*arg) else {
                        unreachable!("a copied result boundary is a block");
                    };
                    let (stmts, value) = (stmts.clone(), *value);
                    self.emit_statement_block(*arg, stmts, value, code);
                    return;
                }
                // A block coerced to a wider type, discarded: its own trailing value is discarded
                // inside the block, before its locals end, as kotlinc coerces the value where the
                // block produces it.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if matches!(self.ir.expr(*arg), IrExpr::Block { .. })
                    && !self.is_transformed_block(*arg)
                    && !self.ir.safe_calls.contains(arg)
                    && !self.ir.is_inline_result_boundary(*arg)
                    && !self.diverges(*arg) =>
                {
                    self.emit_discarding(*arg, code);
                    return;
                }
                // A property assignment is `Unit` even when the Java setter returns the receiver
                // or another value. That coercion is also a declaration-result coercion, and it
                // carries no physical type: `value_ty` names the language result (`kotlin/Long`
                // for a `long` setter) while the invoke leaves the descriptor's return. Drop
                // whatever the stack tracker says the producer pushed. A void call leaves the
                // height unchanged and is not popped.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if *type_operand == krusty::types::Ty::Unit && !self.diverges(*arg) => {
                    if self.is_discarded_boolean_expression(*arg) {
                        self.emit_discarding(*arg, code);
                        return;
                    }
                    // A carried inline result is already on the stack at the landing. Reading it
                    // consumes that resident value and does not change the tracked height, so the
                    // pop is the landing itself: the load stayed before the jump.
                    let carried = matches!(
                        self.ir.expr(*arg),
                        IrExpr::GetValue(index) if self.stack_resident_value == Some(*index)
                    );
                    let before = code.stack_height();
                    self.emit_value(*arg, code);
                    if carried {
                        code.pop();
                    } else {
                        self.drop_pushed_value(*arg, code.stack_height() - before, code);
                    }
                    return;
                }
                // A generic call's erased result is discarded as it is. Reading it as the
                // substituted type (a `checkcast`, an unboxing) exists only for a consumer, and
                // kotlinc pops the erased value. A dependency member's slot is the one its
                // descriptor returns, so the call's own stack effect names what to pop.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if self.is_call_result_boundary(expression, *arg) && !self.diverges(*arg) => {
                    // A suspension point the coroutine transformer closes discards its erased
                    // result at the resumption join, as a discarded suspending call does.
                    if self.transformed_result(*arg).is_some() {
                        self.emit_discarding(*arg, code);
                        return;
                    }
                    let before = code.stack_height();
                    self.emit_value(*arg, code);
                    self.drop_pushed_value(*arg, code.stack_height() - before, code);
                    return;
                }
                // A discarded `x!! as Any` checks nothing past the assertion.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::Cast | krusty::ir::IrTypeOp::CastNonNull,
                    arg,
                    type_operand,
                    ..
                } if matches!(self.ir.expr(*arg), IrExpr::NotNullAssert { .. })
                    && krusty::jvm::physical_type::ir_ty_to_jvm(type_operand)
                        == Ty::obj("java/lang/Object") =>
                {
                    self.emit_discarding(*arg, code);
                    return;
                }
                // The unnamed implicit check reads its temporary and consumes it: there is no
                // duplicate to discard (`aload; invokestatic checkNotNull`).
                IrExpr::NotNullAssert {
                    operand,
                    check: krusty::ir::NullCheck::Unnamed { .. },
                } => {
                    if !self.emit_check_read_at_dropped_value_line(*operand, code) {
                        self.emit_value(*operand, code);
                    }
                    self.box_flexible_value_class_operand(*operand, code);
                    let check = self.cw.methodref(
                        "kotlin/jvm/internal/Intrinsics",
                        "checkNotNull",
                        "(Ljava/lang/Object;)V",
                    );
                    code.invokestatic(check, 1, 0);
                    return;
                }
                IrExpr::LateinitCheck { operand, name } => {
                    self.emit_lateinit_local_read(*operand, name, true, code);
                    return;
                }
                IrExpr::PrimitiveBinOp { op, .. } | IrExpr::Equality { op, .. }
                    if matches!(
                        op,
                        krusty::ir::IrBinOp::Lt
                            | krusty::ir::IrBinOp::Le
                            | krusty::ir::IrBinOp::Gt
                            | krusty::ir::IrBinOp::Ge
                            | krusty::ir::IrBinOp::Eq
                            | krusty::ir::IrBinOp::Ne
                            | krusty::ir::IrBinOp::RefEq
                            | krusty::ir::IrBinOp::RefNe
                    ) =>
                {
                    self.emit_discarded_comparison(expression, code);
                    return;
                }
                // A smart cast is kotlinc's implicit cast, which a discarded value never
                // materializes: only the operand's own effects remain.
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::Cast,
                    flow_proven: true,
                    ..
                } if self.implicit_reference_cast_operand(expression).is_some() => {
                    if let Some(operand) = self.implicit_reference_cast_operand(expression) {
                        self.emit_discarding(operand, code);
                    }
                    return;
                }
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::NotInstanceOf,
                    arg,
                    type_operand,
                    ..
                } => {
                    self.emit_type_operation(
                        expression,
                        krusty::ir::IrTypeOp::InstanceOf,
                        *arg,
                        *type_operand,
                        code,
                    );
                    if !self.diverges(expression) && !code.is_dead() {
                        code.pop();
                    }
                    return;
                }
                IrExpr::ReifiedTypeOp {
                    op: krusty::ir::IrTypeOp::NotInstanceOf,
                    arg,
                    name,
                    erased,
                } => {
                    let instance_of = IrExpr::ReifiedTypeOp {
                        op: krusty::ir::IrTypeOp::InstanceOf,
                        arg: *arg,
                        name: name.clone(),
                        erased: *erased,
                    };
                    self.emit_value_node_after_operand_marks(expression, &instance_of, code);
                    if !self.diverges(expression) && !code.is_dead() {
                        code.pop();
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.emit_discarded_reference_read(expression, node, code) {
            return;
        }
        if self.emit_discarded_boxed_call(expression, node, code) {
            return;
        }
        // `FunctionN.invoke` physically returns `Object`. Narrowing that result to the function's
        // declared type exists only for a consumer; a statement-position invocation discards the
        // erased slot directly, as a discarded generic call does above. Suspension points keep
        // their existing materialization path because the coroutine machine owns their join type.
        let discarded_erased_invocation = matches!(
            node,
            IrExpr::InvokeFunction { ret, .. }
                if !matches!(*ret, krusty::types::Ty::Unit | krusty::types::Ty::Nothing)
                    && !self.machine_suspensions.contains_key(&expression)
                    && self.transformed_result(expression).is_none()
        );
        // A discarded `!!` checks the reference the call left and pops it: narrowing it to the
        // substituted type exists only for a consumer.
        let discarded_assertion = matches!(node, IrExpr::NotNullAssert { .. })
            && self.transformed_result(expression).is_none();
        if discarded_erased_invocation || discarded_assertion {
            self.erased_results.insert(expression);
        }
        let height = code.stack_height();
        let suspension = self.machine_before(expression, code);
        self.open_transformed_suspension(expression, code);
        self.emit_value_node_after_operand_marks(expression, node, code);
        // A discarded root that ends an inlined call forgets the caller's line like a used one.
        self.mark_after_inlined_call(expression, code);
        // `emit_value_node` normally consumes this marker at the invocation. Remove it defensively
        // for aliases whose emission bypasses the ordinary `InvokeFunction` result path.
        self.erased_results.remove(&expression);
        // A statement still suspends. The probe reads the result before it is popped, the same
        // way a used result is probed before its consumer.
        self.probe_intrinsic_suspension(expression, code);
        self.machine_after(suspension, code);
        if self.transformed_result(expression).is_some() {
            // kotlinc discards the erased result itself, without coercing it first.
            self.close_transformed_suspension(
                expression,
                super::transformed_suspensions::SuspensionResult::Discarded,
                code,
            );
            return;
        }
        // A successfully spliced bottom-typed expression has already transferred control (for
        // example, an inline lambda's non-local `return`). It leaves no value to discard. The
        // semantic type is retained on the IR expression even when the selected callable's physical
        // descriptor returns `Object`.
        if self.diverges(expression) {
            return;
        }
        // A non-diverging cast whose result type is `Nothing` (e.g., `null as Nothing` before
        // exception handling/unreachable optimization) still leaves its checked reference operand
        // on the stack when control continues; pop that 1-word reference when discarded.
        let discarded_nothing_cast = matches!(
            node,
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::Cast | krusty::ir::IrTypeOp::CastNonNull,
                ..
            }
        ) && self.value_ty(expression) == krusty::types::Ty::Nothing;
        // An unread assertion leaves whatever reference it checked, not its substituted type.
        if discarded_assertion {
            match code.stack_height() - height {
                2 => code.pop2(),
                1 => code.pop(),
                _ => {}
            }
            return;
        }
        let discarded_ty = if discarded_erased_invocation || discarded_nothing_cast {
            krusty::types::Ty::obj("java/lang/Object")
        } else {
            self.value_ty(expression)
        };
        if slot_words(discarded_ty) > 0 {
            self.operand_lines
                .discarded_values
                .dropped(self.ir.source_line(expression));
        }
        discard(discarded_ty, code);
    }
}

impl Emitter<'_> {
    /// The call beneath the coercions that read its erased result at the substituted type, or
    /// `value` where it is no such read.
    pub(super) fn unread_call_result(&self, mut value: u32) -> u32 {
        while let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(value)
        {
            if !self.is_call_result_boundary(value, *arg)
                || self.diverges(*arg)
                || self.transformed_result(*arg).is_some()
            {
                break;
            }
            value = *arg;
        }
        value
    }

    fn is_discarded_boolean_expression(&self, expression: u32) -> bool {
        if self.machine_suspensions.contains_key(&expression) {
            return false;
        }
        if self.ir.negated_operand(expression).is_some()
            || self.ir.short_circuits.contains_key(&expression)
        {
            return true;
        }
        match self.ir.expr(expression) {
            IrExpr::PrimitiveBinOp { op, .. } | IrExpr::Equality { op, .. } => matches!(
                op,
                krusty::ir::IrBinOp::Lt
                    | krusty::ir::IrBinOp::Le
                    | krusty::ir::IrBinOp::Gt
                    | krusty::ir::IrBinOp::Ge
                    | krusty::ir::IrBinOp::Eq
                    | krusty::ir::IrBinOp::Ne
                    | krusty::ir::IrBinOp::RefEq
                    | krusty::ir::IrBinOp::RefNe
            ),
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::NotInstanceOf,
                ..
            }
            | IrExpr::ReifiedTypeOp {
                op: krusty::ir::IrTypeOp::NotInstanceOf,
                ..
            } => true,
            _ => false,
        }
    }

    pub(super) fn emit_discarded_boolean_operand(&mut self, operand: u32, code: &mut CodeBuilder) {
        if !self.ir.short_circuits.contains_key(&operand)
            && matches!(
                self.ir.expr(operand),
                IrExpr::Block { .. } | IrExpr::When { .. } | IrExpr::Try { .. }
            )
        {
            let before = code.stack_height();
            self.emit_value(operand, code);
            if !self.diverges(operand) && !code.is_dead() {
                match code.stack_height() - before {
                    2 => code.pop2(),
                    1 => code.pop(),
                    _ => {}
                }
            }
            return;
        }
        self.emit_discarding(operand, code);
    }

    /// A value the JVM holds as a reference is dropped as that reference: an unboxing exists only
    /// for a consumer. An array element stays its wrapper, `!!` checks a generic call's erased
    /// result, and a cast checks and casts without unboxing. `false`, having emitted nothing, for
    /// anything else.
    fn emit_discarded_reference_read(
        &mut self,
        expression: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) -> bool {
        if self.machine_suspensions.contains_key(&expression)
            || self.transformed_result(expression).is_some()
        {
            return false;
        }
        if self.emit_retained_array_element(expression, code).is_some() {
            code.pop();
            return true;
        }
        match node {
            IrExpr::NotNullAssert {
                operand,
                check: krusty::ir::NullCheck::Source,
            } => {
                let Some(call) = self.scalar_read_of_erased_call(*operand) else {
                    return false;
                };
                self.emit_value(call, code);
                code.dup();
                let check = self.cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "checkNotNull",
                    "(Ljava/lang/Object;)V",
                );
                code.invokestatic(check, 1, 0);
                code.pop();
                true
            }
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::CastNonNull,
                ..
            } if self.value_ty(expression).is_jvm_scalar() => {
                let before = code.stack_height();
                let inserted = self.erased_results.insert(expression);
                self.emit_value(expression, code);
                if inserted {
                    self.erased_results.remove(&expression);
                }
                if !self.diverges(expression) && !code.is_dead() {
                    match code.stack_height() - before {
                        2 => code.pop2(),
                        1 => code.pop(),
                        _ => {}
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// Kotlin's polymorphic signature lowering propagates a discarded result through its
    /// contributing expressions. A typed branch join still receives `Unit` from a void call.
    fn with_unit_polymorphic_results(&mut self, expression: u32, emit: impl FnOnce(&mut Self)) {
        let mut pending = vec![expression];
        let mut added = Vec::new();
        let mut visited = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !visited.insert(expression) {
                continue;
            }
            match self.ir.expr(expression) {
                IrExpr::Call { .. }
                    if self
                        .default_call_operands
                        .has_polymorphic_object_result(expression)
                        && self.polymorphic_results.unit_joins.insert(expression) =>
                {
                    added.push(expression);
                }
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => {
                    pending.push(*arg);
                }
                IrExpr::Block { stmts, value } => {
                    pending.extend(value.or_else(|| stmts.last().copied()));
                }
                IrExpr::When { branches, .. } => {
                    pending.extend(branches.iter().map(|(_, branch)| *branch));
                }
                IrExpr::Try { body, catches, .. } => {
                    pending.push(*body);
                    pending.extend(catches.iter().map(|catch| catch.body));
                }
                _ => {}
            }
        }
        emit(self);
        for expression in added {
            self.polymorphic_results.unit_joins.remove(&expression);
        }
    }

    /// Whether the value of `expression` is, however nested in blocks, branches, and `try`s, that
    /// of a signature-polymorphic call with an `Object` result.
    pub(super) fn ends_in_polymorphic_call(&self, expression: u32) -> bool {
        match self.ir.expr(expression) {
            IrExpr::Call { .. } => self
                .default_call_operands
                .has_polymorphic_object_result(expression),
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.ends_in_polymorphic_call(*arg),
            IrExpr::Block { stmts, value } => value
                .or_else(|| stmts.last().copied())
                .is_some_and(|tail| self.ends_in_polymorphic_call(tail)),
            IrExpr::When { branches, .. } => branches
                .iter()
                .any(|(_, body)| self.ends_in_polymorphic_call(*body)),
            IrExpr::Try { body, catches, .. } => {
                self.ends_in_polymorphic_call(*body)
                    || catches
                        .iter()
                        .any(|catch| self.ends_in_polymorphic_call(catch.body))
            }
            _ => false,
        }
    }

    /// Emit a discarded signature-polymorphic call, or the cast-free coercion of its `Object`
    /// result, invoked as returning `void`: nothing is left to pop. `false`, having emitted
    /// nothing, for anything else.
    fn emit_discarded_polymorphic_call(
        &mut self,
        expression: u32,
        node: &IrExpr,
        code: &mut CodeBuilder,
    ) -> bool {
        let mut call = node;
        let mut call_id = Some(expression);
        while let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = call
        {
            call_id = Some(*arg);
            call = self.ir.expr(*arg);
        }
        let Some(call_id) = call_id.filter(|_| matches!(call, IrExpr::Call { .. })) else {
            return false;
        };
        if !self
            .default_call_operands
            .has_polymorphic_object_result(call_id)
        {
            return false;
        }
        self.with_void_polymorphic_result(call_id, |emitter| emitter.emit_value(call_id, code));
        true
    }
}

/// Pop a value of type `t` (two words for `long`/`double`, none for `void`).
pub(super) fn discard(t: Ty, code: &mut CodeBuilder) {
    match slot_words(t) {
        2 => code.pop2(),
        1 => code.pop(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{
        Callee, EqualityMode, IrBinOp, IrConst, IrExpr, IrFile, IrFunction, IrShortCircuitKind,
        IrTypeOp, IrWhenOrigin,
    };
    use krusty::jvm::class_node::ClassNode;
    use krusty::jvm::method_node::Insn;
    use krusty::types::Ty;

    const POP: u8 = 0x57;
    const POP2: u8 = 0x58;
    const RETURN: u8 = 0xb1;
    const LCMP: u8 = 0x94;
    const FCMPG: u8 = 0x96;
    const DCMPG: u8 = 0x98;
    const IFEQ: u8 = 0x99;
    const IFNE: u8 = 0x9a;

    fn add_discard_test_fn(ir: &mut IrFile, name: &str, params: Vec<Ty>, stmt: krusty::ir::ExprId) {
        let unit = ir.add_expr(IrExpr::UnitInstance);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![stmt],
            value: Some(unit),
        });
        ir.add_fun(IrFunction {
            name: name.into(),
            params,
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
    }

    fn emitted_insns(ir: &IrFile, method_name: &str) -> Vec<Insn> {
        let run = EmitRun::default();
        let classes = emit_for_test(ir, "TestKt", &run)
            .unwrap_or_else(|| panic!("emission failed: {:?}", run.emit_error()));
        let (_, bytes) = classes
            .iter()
            .find(|(name, _)| name == "TestKt")
            .expect("TestKt class");
        let parsed = ClassNode::read_for_comparison(bytes).expect("valid classfile");
        parsed
            .methods
            .iter()
            .find(|m| m.name == method_name)
            .and_then(|m| m.code.as_ref())
            .expect("method code")
            .instructions()
            .cloned()
            .collect()
    }

    #[test]
    fn discarded_negation_comparison_and_not_instanceof_avoid_redundant_branches() {
        let mut ir = IrFile::default();

        // Helper returning Boolean: fun flag(): Boolean
        let flag_body = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let flag_fn = ir.add_fun(IrFunction {
            name: "flag".into(),
            params: vec![],
            ret: Ty::Boolean,
            body: Some(flag_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let int_body = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let int_fn = ir.add_fun(IrFunction {
            name: "nextInt".into(),
            params: vec![],
            ret: Ty::Int,
            body: Some(int_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let long_body = ir.add_expr(IrExpr::Const(IrConst::Long(1)));
        let long_fn = ir.add_fun(IrFunction {
            name: "nextLong".into(),
            params: vec![],
            ret: Ty::Long,
            body: Some(long_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        // 1. `!flag()`
        let c1 = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: flag_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let n1 = ir.add_negation(c1);
        add_discard_test_fn(&mut ir, "discardNegatedCall", vec![], n1);

        // 2. `a !is String`
        let obj = ir.add_expr(IrExpr::GetValue(0));
        let not_is = ir.add_expr(IrExpr::type_op(
            IrTypeOp::NotInstanceOf,
            obj,
            Ty::obj("java/lang/String"),
        ));
        add_discard_test_fn(
            &mut ir,
            "discardNotInstanceOf",
            vec![Ty::obj("java/lang/Object")],
            not_is,
        );

        // 3. Local `a < b` (elided via pop-backward) vs call `nextInt() < nextInt()` and `nextLong() == nextLong()`.
        let i0 = ir.add_expr(IrExpr::GetValue(0));
        let i1 = ir.add_expr(IrExpr::GetValue(1));
        let int_lt_local = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, i0, i1));
        add_discard_test_fn(
            &mut ir,
            "discardLocalIntLt",
            vec![Ty::Int, Ty::Int],
            int_lt_local,
        );

        let ic0 = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: int_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let ic1 = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: int_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let int_lt = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, ic0, ic1));
        add_discard_test_fn(&mut ir, "discardCallIntLt", vec![], int_lt);

        let lc0 = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: long_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let lc1 = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: long_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let long_eq = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Eq,
            mode: EqualityMode::Primitive,
            lhs: lc0,
            rhs: lc1,
        });
        add_discard_test_fn(&mut ir, "discardCallLongEq", vec![], long_eq);

        // 4. `s === null` and `s != other`
        let s0 = ir.add_expr(IrExpr::GetValue(0));
        let null_c = ir.add_expr(IrExpr::Const(IrConst::Null));
        let ref_null = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::RefEq, s0, null_c));
        add_discard_test_fn(
            &mut ir,
            "discardRefNull",
            vec![Ty::nullable(Ty::obj("java/lang/Object"))],
            ref_null,
        );

        let o0 = ir.add_expr(IrExpr::GetValue(0));
        let o1 = ir.add_expr(IrExpr::GetValue(1));
        let obj_ne = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Ne,
            mode: EqualityMode::Structural,
            lhs: o0,
            rhs: o1,
        });
        add_discard_test_fn(
            &mut ir,
            "discardObjNe",
            vec![Ty::obj("java/lang/Object"), Ty::obj("java/lang/Object")],
            obj_ne,
        );

        // 5. `!(flag() && flag())`
        let c_first = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: flag_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let c_second = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: flag_fn,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![],
        });
        let f_const = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let and_when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(c_first), c_second), (None, f_const)],
            origin: IrWhenOrigin::Synthesized,
        });
        ir.short_circuits.insert(and_when, IrShortCircuitKind::And);
        let neg_and = ir.add_negation(and_when);
        add_discard_test_fn(&mut ir, "discardNegatedAnd", vec![], neg_and);

        // 6. `d1 == d2` and `d1 != d2` keep `dcmpg; ifne` without materializing negation.
        let d0 = ir.add_expr(IrExpr::GetValue(0));
        let d1 = ir.add_expr(IrExpr::GetValue(1));
        let dbl_eq = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Eq,
            mode: EqualityMode::Ieee754,
            lhs: d0,
            rhs: d1,
        });
        add_discard_test_fn(
            &mut ir,
            "discardDoubleEq",
            vec![Ty::Double, Ty::Double],
            dbl_eq,
        );

        let d2 = ir.add_expr(IrExpr::GetValue(0));
        let d3 = ir.add_expr(IrExpr::GetValue(1));
        let dbl_ne = ir.add_expr(IrExpr::Equality {
            op: IrBinOp::Ne,
            mode: EqualityMode::Ieee754,
            lhs: d2,
            rhs: d3,
        });
        add_discard_test_fn(
            &mut ir,
            "discardDoubleNe",
            vec![Ty::Double, Ty::Double],
            dbl_ne,
        );

        let neg_call_insns = emitted_insns(&ir, "discardNegatedCall");
        assert!(neg_call_insns
            .iter()
            .all(|insn| !matches!(insn, Insn::Jump { .. })));
        assert!(neg_call_insns.contains(&Insn::Op(POP)));

        let not_is_insns = emitted_insns(&ir, "discardNotInstanceOf");
        assert!(not_is_insns
            .iter()
            .all(|insn| !matches!(insn, Insn::Jump { .. })));
        assert!(not_is_insns.contains(&Insn::Op(POP)));

        assert_eq!(emitted_insns(&ir, "discardLocalIntLt"), [Insn::Op(RETURN)]);

        let int_lt_insns = emitted_insns(&ir, "discardCallIntLt");
        assert!(int_lt_insns
            .iter()
            .all(|insn| !matches!(insn, Insn::Jump { .. })));
        assert_eq!(
            int_lt_insns.iter().filter(|i| **i == Insn::Op(POP)).count(),
            2
        );

        let long_eq_insns = emitted_insns(&ir, "discardCallLongEq");
        assert!(long_eq_insns
            .iter()
            .all(|insn| !matches!(insn, Insn::Jump { .. }) && *insn != Insn::Op(LCMP)));
        assert_eq!(
            long_eq_insns
                .iter()
                .filter(|i| **i == Insn::Op(POP2))
                .count(),
            2
        );

        // Local ref null check is eliminated completely by pop-backward (`aload_0; pop` -> `return`).
        assert_eq!(emitted_insns(&ir, "discardRefNull"), [Insn::Op(RETURN)]);

        let obj_ne_insns = emitted_insns(&ir, "discardObjNe");
        assert!(obj_ne_insns
            .iter()
            .all(|insn| !matches!(insn, Insn::Jump { .. })));
        assert!(obj_ne_insns.contains(&Insn::Op(POP)));

        let neg_and_insns = emitted_insns(&ir, "discardNegatedAnd");
        let jumps: Vec<u8> = neg_and_insns
            .iter()
            .filter_map(|insn| match insn {
                Insn::Jump { op, .. } => Some(*op),
                _ => None,
            })
            .collect();
        assert_eq!(jumps, [IFEQ]);
        assert!(neg_and_insns.contains(&Insn::Op(POP)));

        let dbl_eq_insns = emitted_insns(&ir, "discardDoubleEq");
        let dbl_ne_insns = emitted_insns(&ir, "discardDoubleNe");
        assert_eq!(dbl_eq_insns, dbl_ne_insns);
        assert!(dbl_ne_insns.contains(&Insn::Op(DCMPG)));
        assert!(!dbl_ne_insns.contains(&Insn::Op(FCMPG)));
        let ne_jumps: Vec<u8> = dbl_ne_insns
            .iter()
            .filter_map(|insn| match insn {
                Insn::Jump { op, .. } => Some(*op),
                _ => None,
            })
            .collect();
        assert_eq!(ne_jumps, [IFNE]);
    }
}
