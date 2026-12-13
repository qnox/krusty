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
        if !matches!(node, IrExpr::UnitInstance)
            && crate::line_numbers::marks_line_at_start(self.ir, expression)
        {
            self.mark_expression_start(expression, code);
        }
        self.mark_suspend_call_line(expression, code);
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
            self.emit_value(*producer, code);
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
            match node {
                // A copied inline body's terminal `Unit` carries its mapped closing line on a
                // `nop`, even though the value itself is not materialized.
                IrExpr::UnitInstance => {
                    if self.has_retained_mapped_inline_unit_line(expression) {
                        self.mark_expression_start(expression, code);
                        code.nop();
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
                        match code.stack_height() - before {
                            1 => code.pop(),
                            2 => code.pop2(),
                            _ => {}
                        }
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
                    match code.stack_height() - before {
                        2 => code.pop2(),
                        1 => code.pop(),
                        _ => {}
                    }
                    return;
                }
                // The unnamed implicit check reads its temporary and consumes it: there is no
                // duplicate to discard (`aload; invokestatic checkNotNull`).
                IrExpr::NotNullAssert {
                    operand,
                    check: krusty::ir::NullCheck::Unnamed { .. },
                } => {
                    self.emit_value(*operand, code);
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
                _ => {}
            }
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
        if discarded_erased_invocation {
            self.erased_results.insert(expression);
        }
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
        discard(
            if discarded_erased_invocation || discarded_nothing_cast {
                krusty::types::Ty::obj("java/lang/Object")
            } else {
                self.value_ty(expression)
            },
            code,
        );
    }
}

impl Emitter<'_> {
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
