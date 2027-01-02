//! Suspension points of a function whose state machine kotlinc's coroutine transformer builds
//! from the finished method (`jvm::suspend::bytecode_machine`).
//!
//! Such a body is emitted as kotlinc's codegen emits it: each suspend call between
//! `InlineMarker.beforeInlineCall()` and `afterInlineCall()`, its invoke between `mark(0)` and
//! `mark(1)` (with `mark(11)` before a call whose result is `Unit`), and the call's erased `Object`
//! result coerced to the callee's declared result after the markers. A call whose resumption
//! delivers the box of the value-class carrier it returns unboxes it right after `mark(1)`,
//! between `mark(8)` and `mark(9)`: the transformer moves that unboxing to the resume path. The transformer reads the
//! markers, builds the machine and deletes them when the class is written.

use krusty::fx_hash::{HashMap, HashSet};
use std::cell::RefCell;

use super::scalar_coercion::{semantic_scalar_adapter, unbox_prim_from};
use super::{jvm_declared_ty, EmitRun, Emitter};
use crate::suspend::{ContinuationMetadata, TransformedMachine};
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::jvm::bytecode::CodegenMarker;
use krusty::jvm::bytecode_passes::coroutines::markers::SuspendMarker;
use krusty::jvm::bytecode_passes::coroutines::CoroutinePolicy;
use krusty::jvm::classfile::{
    ClassWriter, CodeBuilder, CoroutineOutcome, CoroutineRequest, TransformedCoroutine,
};
use krusty::types::{InlineExpansionMode, Ty, TypeName};

/// The suspension points of the function being emitted, by call, with each callee's declared
/// result, and the continuation reads written as fake continuations. Empty for every function the
/// transformer does not take.
#[derive(Default)]
pub(super) struct TransformedSuspensions {
    results: HashMap<ExprId, Ty>,
    /// The value class and carrier of each point whose resumption delivers the box.
    resumed_boxes: HashMap<ExprId, (TypeName, Ty)>,
    fake_continuations: HashSet<ExprId>,
    /// The continuation reads that bind an inlined suspend function's `$completion`: kotlinc's
    /// inliner stores the bare fake continuation, with no cast ahead of the store.
    bound_continuations: HashSet<ExprId>,
    /// Points a body kept for inlining writes without markers: invokes of an inline lambda
    /// parameter, which the inlining caller replaces with the lambda's body.
    inlined: HashSet<ExprId>,
    /// Suspension calls whose `$$forInline` body was spliced rather than invoked, so they emitted
    /// no `BeforeSuspend` marker and must not emit a trailing `AfterSuspend` or `unbox_on_resume`.
    spliced: HashSet<ExprId>,
    /// The local declaration's initializer being emitted, while it is emitted: kotlinc's
    /// `visitVariable` marks the initializer's line before casting its value.
    initializer: DeclaredInitializer,
    /// The body is a suspend lambda's placed one, whose calls pass the bare fake continuation.
    placed_lambda: bool,
    /// While an inline lambda's body the emitter places is emitted, the number of inline frames
    /// open in the frame when it began.
    inline_lambda_frames: Option<usize>,
    /// The body is kept for an inlining caller: no transformer runs over it, so the markers it
    /// keeps are written as the `InlineMarker` calls the class file holds.
    kept_for_inlining: bool,
    /// The invokes of inline lambda parameters in a body kept for inlining, in order: kotlinc marks
    /// the start of an invoke that follows one returning `Unit` as a suspension point.
    inlined_order: Vec<ExprId>,
    /// The `nop` of a copied body's closing line, owed to the fall-through return that follows:
    /// kotlinc writes the function's own closing line before it.
    owed_closing_nop: Option<usize>,
    /// Unnamed local value slots bound directly from an erased suspension point in this function.
    result_temporaries: HashSet<u32>,
    /// Conditional closing lines owed inside their last branches to those branches' suspension calls:
    /// kotlinc writes each reference closing line before the resumed value's cast, and closes
    /// branch-block locals before the cast or unboxing the transformer inserts after.
    pub(super) closing_line_before_cast: HashMap<ExprId, ClosingLineBeforeCast>,
}

/// A conditional's closing line owed inside its last branch to that branch's suspension call.
#[derive(Clone, Copy)]
pub(super) struct ClosingLineBeforeCast {
    pub(super) owner: ExprId,
    pub(super) line: u32,
    pub(super) owner_depth: usize,
}

/// What a local declaration's initializer is, as far as the suspension points kotlinc's coroutine
/// transformer takes are concerned.
#[derive(Clone, Copy, Default)]
pub(super) struct DeclaredInitializer {
    /// The suspension point the initializer is, through coercions and statement-less blocks.
    point: Option<ExprId>,
    /// The copied inline body the initializer is under coercions alone: its caller's line is the
    /// one `visitVariable` writes again once the copied frame has returned.
    copied_frame: Option<ExprId>,
}

/// What a suspension point leaves on the stack after its invoke.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SuspensionResult {
    /// The callee's declared result.
    Declared,
    /// Nothing: the result is discarded.
    Discarded,
    /// The erased `Object` result as the invoke left it.
    Erased,
}

impl Emitter<'_> {
    /// Owe the `nop` of a copied body's closing line to the return that follows it. The debt
    /// holds only while no other line is marked in between.
    pub(super) fn owe_closing_nop(&mut self, code: &CodeBuilder) {
        self.transformed_suspensions.owed_closing_nop = Some(code.line_marks().len());
    }

    /// Whether the code still ends on the closing line whose `nop` is owed.
    pub(super) fn owes_closing_nop(&self, code: &CodeBuilder) -> bool {
        self.transformed_suspensions.owed_closing_nop == Some(code.line_marks().len())
    }

    /// Pay the owed closing `nop`, when there is one.
    pub(super) fn pay_closing_nop(&mut self, code: &mut CodeBuilder) {
        if self
            .transformed_suspensions
            .owed_closing_nop
            .take()
            .is_some()
        {
            code.nop();
        }
    }

    /// Whether kotlinc's coroutine transformer builds this method's machine: its suspension
    /// markers are then written as the body's own markers (stand-ins unless kept for inlining).
    pub(super) fn transformer_owns_method(&self) -> bool {
        !self.transformed_suspensions.results.is_empty()
    }

    /// Whether suspension `InlineMarker.mark` calls in this body use internal stand-in opcodes for
    /// this class's coroutine transformer rather than real `InlineMarker` calls for an inlining
    /// caller.
    pub(super) fn uses_suspend_marker_stand_ins(&self) -> bool {
        self.transformer_owns_method() && !self.transformed_suspensions.kept_for_inlining
    }

    /// The declared result of `e` when it is a suspension point the transformer takes.
    pub(super) fn transformed_result(&self, e: ExprId) -> Option<Ty> {
        self.transformed_suspensions.results.get(&e).copied()
    }

    /// Track whether local value `index` is currently bound from an unnamed erased suspension
    /// point within the function being emitted.
    pub(super) fn record_suspension_result_temporary(
        &mut self,
        index: u32,
        named: bool,
        initializer: Option<ExprId>,
    ) {
        if !named && initializer.is_some_and(|init| self.erased_suspension_point(init).is_some()) {
            self.transformed_suspensions
                .result_temporaries
                .insert(index);
        } else {
            self.transformed_suspensions
                .result_temporaries
                .remove(&index);
        }
    }

    /// Whether `index` was bound in this function as an unnamed suspension result temporary.
    pub(super) fn is_suspension_result_temporary(&self, index: u32) -> bool {
        self.transformed_suspensions
            .result_temporaries
            .contains(&index)
    }

    /// Write continuation read `e` as kotlinc's fake continuation, when it is one: the transformer
    /// replaces it with the machine's continuation. `false`, having written nothing, otherwise.
    /// A suspend lambda's placed body reads every continuation as one: kotlinc compiled it as a
    /// lambda method of its own.
    pub(super) fn emit_fake_continuation(&mut self, e: ExprId, code: &mut CodeBuilder) -> bool {
        // A body kept for inlining has no machine of its own: a lambda written in it, which kotlinc
        // compiles as a method of its own, reads the continuation as the fake one.
        let in_kept_lambda =
            self.transformed_suspensions.kept_for_inlining && self.continuation_is_lambda_value();
        let placed = self.transformed_suspensions.placed_lambda || in_kept_lambda;
        if !self.is_fake_continuation(e) && !placed {
            return false;
        }
        if placed
            || self
                .transformed_suspensions
                .bound_continuations
                .contains(&e)
        {
            // `addFakeContinuationMarker`: the call takes the `null` as its continuation.
            self.emit_suspend_marker(SuspendMarker::FakeContinuation, code);
            code.aconst_null();
        } else {
            self.load_fake_continuation(code);
        }
        true
    }

    /// Write `reads`, the continuation reads of a lambda body a suspend inline call places, as
    /// the bare fake continuations kotlinc's lambda passes, until
    /// [`Self::leave_placed_fake_continuations`]. Returns the previous placed-lambda state.
    pub(super) fn enter_placed_fake_continuations(&mut self, reads: &[ExprId]) -> bool {
        let caller = self.transformed_suspensions.placed_lambda;
        if !reads.is_empty() {
            self.transformed_suspensions
                .fake_continuations
                .extend(reads.iter().copied());
            self.transformed_suspensions.placed_lambda = true;
        }
        caller
    }

    pub(super) fn leave_placed_fake_continuations(&mut self, reads: &[ExprId], caller: bool) {
        for read in reads {
            self.transformed_suspensions.fake_continuations.remove(read);
        }
        self.transformed_suspensions.placed_lambda = caller;
    }

    /// Whether `e` reads kotlinc's fake continuation rather than the function's own.
    pub(super) fn is_fake_continuation(&self, e: ExprId) -> bool {
        self.transformed_suspensions.fake_continuations.contains(&e)
    }

    /// Enter an inline lambda's body placed in the current frame, returning the previous state
    /// for [`Self::leave_inline_lambda_body`].
    pub(super) fn enter_inline_lambda_body(&mut self) -> Option<usize> {
        let open = self.frame.open_inline_frames().count();
        self.transformed_suspensions
            .inline_lambda_frames
            .replace(open)
    }

    /// Restore the state [`Self::enter_inline_lambda_body`] returned.
    pub(super) fn leave_inline_lambda_body(&mut self, previous: Option<usize>) {
        self.transformed_suspensions.inline_lambda_frames = previous;
    }

    /// Whether code emitted now belongs to a placed inline lambda body.
    pub(super) fn in_placed_inline_lambda(&self) -> bool {
        self.transformed_suspensions.inline_lambda_frames.is_some()
    }

    /// Whether the innermost frame the code being emitted belongs to is an inline lambda's
    /// rather than a function's. kotlinc compiles each lambda body as a method of its own, which
    /// reads the continuation as a value the inliner binds, never as a local of the method it
    /// is inlined into. A frame common lowering spliced is the innermost when it is open above
    /// the lambda body the emitter placed.
    pub(super) fn continuation_is_lambda_value(&self) -> bool {
        let placed = self.transformed_suspensions.inline_lambda_frames;
        let innermost_spliced = self
            .frame
            .open_inline_frames()
            .skip(placed.unwrap_or(0))
            .last();
        match innermost_spliced {
            Some(marker) => matches!(
                self.ir.debug_local_provenance(marker),
                Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
            ),
            None => placed.is_some(),
        }
    }

    /// kotlinc's fake continuation, cast to the interface the block's parameter and the probe take.
    pub(super) fn load_fake_continuation(&mut self, code: &mut CodeBuilder) {
        self.emit_suspend_marker(SuspendMarker::FakeContinuation, code);
        code.aconst_null();
        let continuation = self.cw.class_ref("kotlin/coroutines/Continuation");
        code.checkcast(continuation);
    }

    /// Note that `initializer`, a local declaration's, is about to be emitted, returning the
    /// initializer noted before it for [`Self::leave_declared_initializer`]. A coercion to a
    /// reference type or a statement-less block around a suspension point is that point.
    pub(super) fn enter_declared_initializer(
        &mut self,
        initializer: ExprId,
    ) -> DeclaredInitializer {
        let mut copied_frame = initializer;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(copied_frame)
        {
            copied_frame = *arg;
        }
        let copied_frame =
            matches!(self.ir.expr(copied_frame), IrExpr::Block { .. }).then_some(copied_frame);
        let mut e = initializer;
        loop {
            e = match self.ir.expr(e) {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() => *value,
                _ => break,
            };
        }
        let point = self.transformed_result(e).map(|_| e);
        std::mem::replace(
            &mut self.transformed_suspensions.initializer,
            DeclaredInitializer {
                point,
                copied_frame,
            },
        )
    }

    /// Whether `block` is the copied inline body that is the value of the source declaration's
    /// initializer being emitted, under coercions alone.
    pub(super) fn is_declared_initializer_frame(&self, block: ExprId) -> bool {
        self.transformed_suspensions.initializer.copied_frame == Some(block)
    }

    /// Restore the initializer noted before [`Self::enter_declared_initializer`].
    pub(super) fn leave_declared_initializer(&mut self, previous: DeclaredInitializer) {
        self.transformed_suspensions.initializer = previous;
    }

    /// The suspension call a conditional's last branch ends in, through a `when` subject block,
    /// branch blocks, and implicit coercions around its value.
    pub(super) fn last_branch_suspension(&self, conditional: ExprId) -> Option<ExprId> {
        let when_expr = match self.ir.expr(conditional) {
            IrExpr::When { .. } => conditional,
            IrExpr::Block {
                value: Some(inner), ..
            } if matches!(self.ir.expr(*inner), IrExpr::When { .. }) => *inner,
            _ => return None,
        };
        let IrExpr::When { branches, .. } = self.ir.expr(when_expr) else {
            return None;
        };
        let mut value = branches.last()?.1;
        loop {
            match self.ir.expr(value) {
                IrExpr::Block {
                    value: Some(inner), ..
                } => value = *inner,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => value = *arg,
                _ => break,
            }
        }
        self.transformed_result(value).map(|_| value)
    }

    /// Whether `e` is a `suspendCoroutineUninterceptedOrReturn` block the transformer takes, whose
    /// probe reads the fake continuation.
    pub(super) fn is_transformed_block(&self, e: ExprId) -> bool {
        self.transformed_result(e).is_some() && self.ir.is_unintercepted_suspension(e)
    }

    /// Emit `e`, a value coerced to `target`, leaving the erased `Object` result when it is a
    /// suspension point and `target` is `Object`: kotlinc coerces a suspension point's result only
    /// for a consumer that needs a narrower type, so `return step()` returns the result as is.
    /// `false`, having emitted nothing, for anything else.
    pub(super) fn emit_erased_suspension_result(
        &mut self,
        e: ExprId,
        target: Ty,
        code: &mut CodeBuilder,
    ) -> bool {
        if target != Ty::obj("java/lang/Object") {
            return false;
        }
        if self.erased_suspension_point(e).is_some() {
            self.emit_erased_suspension(e, code);
            return true;
        }
        if let Some(tail) = self.erased_block_suspension_tail(e) {
            self.erased_results.insert(tail);
            self.emit_value(e, code);
            self.erased_results.remove(&tail);
            return true;
        }
        if let Some(body) = self.erased_copied_body(e) {
            // The body returns the point's erased result as it is, so a scalar coercion between
            // it and the `Object` consumer has nothing to box again.
            self.erased_results.insert(body);
            self.emit_value(body, code);
            self.erased_results.remove(&body);
            return true;
        }
        false
    }

    /// The copied inline body `e` reads, under implicit coercions, when the body returns a
    /// suspension point's erased `Object` result as its declaration does.
    pub(super) fn erased_copied_body(&self, mut e: ExprId) -> Option<ExprId> {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(e)
        {
            e = *arg;
        }
        let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(e)
        else {
            return None;
        };
        (self.ir.is_inline_result_boundary(e)
            && self.erases_copied_frame_result(e)
            && self.copied_frame_suspension_point(*value).is_some())
        .then_some(e)
    }

    /// Trailing suspension point of a value block whose preceding statements still run for effect
    /// before that suspension leaves its erased `Object` result directly on the stack.
    pub(super) fn erased_block_suspension_tail(&self, mut e: ExprId) -> Option<ExprId> {
        while let IrExpr::Block {
            value: Some(inner), ..
        } = *self.ir.expr(e)
        {
            if self.transformed_result(e).is_some()
                || self.ir.postfix_updates.contains(&e)
                || self.ir.external_frame_closes.contains_key(&e)
                || self.ir.is_inline_copy(e)
            {
                break;
            }
            if self.erased_suspension_point(inner).is_some() {
                return Some(inner);
            }
            e = inner;
        }
        None
    }

    /// The suspension point `e` reads, when its value is that point's erased `Object` result up to
    /// operations that keep the slot: an implicit coercion to a reference type (nor does the one
    /// narrowing a dependency's erased result to its declared type change it), a statement-less
    /// block (like the one a value-class tail that already is the callee's box leaves), and a `!!`,
    /// which checks the value in the slot that produced it. `None` for a point whose result is
    /// `Unit` (unless its declared result is a type parameter that `Unit` replaced), and for any other value.
    pub(super) fn erased_suspension_point(&self, mut e: ExprId) -> Option<ExprId> {
        loop {
            e = match self.ir.expr(e) {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if super::ir_ty_to_jvm(type_operand).is_reference()
                    || self.transformed_result(*arg).is_some() =>
                {
                    *arg
                }
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() => *value,
                IrExpr::NotNullAssert { operand, .. }
                    if super::ir_ty_to_jvm(&self.value_ty(*operand)).is_reference() =>
                {
                    *operand
                }
                _ => break,
            };
        }
        // Keep value-class resumptions on their declared carrier path, as before the
        // erased-result consumer split.
        (self
            .transformed_result(e)
            .is_some_and(|result| result != Ty::Unit || self.returns_erased_generic_unit(e))
            && !self.transformed_suspensions.resumed_boxes.contains_key(&e))
        .then_some(e)
    }

    /// The line kotlinc marks between the store and the reload of a platform check's temporary
    /// over a suspension result: the line in effect before the suspending call marked its own.
    /// Where the receiver and the call share one line there is none, and the temporary stays a
    /// `dup` (kotlinc's temporary elimination folds it).
    fn line_before_checked_suspension(
        &self,
        operand: ExprId,
        marks_before: usize,
        code: &CodeBuilder,
    ) -> Option<u32> {
        let call = self.suspend_call_under_result_casts(operand)?;
        self.transformed_result(call)?;
        let call_line = self.ir.source_line(call)?;
        let marks = code.line_marks();
        marks[marks_before..]
            .iter()
            .rev()
            .map(|&(_, line)| u32::from(line))
            .find(|&line| line != call_line)
    }

    /// kotlinc's check of a platform value that a suspension returned: the result is stored in
    /// the check's temporary, the line before the call is marked, and the temporary is read
    /// for the check and again as the value (`astore; aload; ldc; checkNotNullExpressionValue;
    /// aload`). The mark between the store and the first read keeps the temporary.
    fn emit_spilled_platform_check(
        &mut self,
        operand: ExprId,
        message: &str,
        line: u32,
        code: &mut CodeBuilder,
    ) {
        let ty = self.value_ty(operand);
        let temp = self
            .frame
            .enter_temp(super::frame_map::TempRole::PlatformValueCheck, ty);
        let slot = temp.slot();
        super::store(ty, slot, code);
        code.mark_line(line);
        super::load(ty, slot, code);
        code.push_string(message, self.cw);
        let check = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "checkNotNullExpressionValue",
            "(Ljava/lang/Object;Ljava/lang/String;)V",
        );
        code.invokestatic(check, 2, 0);
        super::load(ty, slot, code);
        self.frame.leave_temp(temp);
        // The cast of the checked value marks the call's own line again, which kotlinc's check
        // block (all at the line it marked) does not.
        if let Some(call_line) = self
            .suspend_call_under_result_casts(operand)
            .and_then(|call| self.ir.source_line(call))
        {
            code.skip_next_mark_of(call_line);
        }
    }

    /// Emit `e`, whose [`Self::erased_suspension_point`] is a point, leaving the point's erased
    /// `Object` result checked by every `!!` between them.
    pub(super) fn emit_erased_suspension(&mut self, e: ExprId, code: &mut CodeBuilder) {
        if let Some(&(slot, ty)) = self.held_invoke_results.get(&e) {
            crate::ir_emit::load(ty, slot, code);
            return;
        }
        // The point marks where it starts before its operands, and so does a source `!!` over it,
        // as any intrinsic call. Every other wrapper writes nothing of its own.
        let marks_start = match self.ir.expr(e) {
            IrExpr::NotNullAssert { check, .. } => matches!(check, krusty::ir::NullCheck::Source),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
            | IrExpr::Block { value: Some(_), .. } => self.transformed_result(e).is_some(),
            _ => true,
        };
        if marks_start {
            self.mark_expression_start(e, code);
        }
        match self.ir.expr(e) {
            IrExpr::NotNullAssert { operand, check } => {
                let (operand, check) = (*operand, check.clone());
                let marks_before = code.line_marks().len();
                self.emit_erased_suspension(operand, code);
                // Only kotlinc's own named check keeps a temporary over the suspension result;
                // a source `!!` checks a duplicate of the value, on whatever line it stands.
                if let krusty::ir::NullCheck::Named { message, .. } = &check {
                    if let Some(line) =
                        self.line_before_checked_suspension(operand, marks_before, code)
                    {
                        self.emit_spilled_platform_check(operand, message, line, code);
                        return;
                    }
                }
                self.emit_null_assertion_check(e, operand, &check, code);
                return;
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg: inner,
                ..
            }
            | IrExpr::Block {
                value: Some(inner), ..
            } if self.transformed_result(e).is_none() => {
                let inner = *inner;
                self.emit_erased_suspension(inner, code);
                return;
            }
            _ => {}
        }
        self.open_transformed_suspension(e, code);
        let node = self.ir.expr(e).clone();
        self.emit_value_node(e, &node, code);
        self.mark_after_inlined_call(e, code);
        self.probe_intrinsic_suspension(e, code);
        self.close_transformed_suspension(e, SuspensionResult::Erased, code);
    }

    /// Mark where a call's own invoke starts: its line and, for a suspension point, the markers
    /// kotlinc's codegen writes right before the invoke, after the arguments.
    pub(super) fn mark_call_start(&mut self, e: ExprId, code: &mut CodeBuilder) {
        self.mark_dispatch_line(e, code);
        let Some(result) = self.transformed_result(e) else {
            return;
        };
        if !self.is_marked(e) {
            let follows_unit = self.follows_unit_invoke(e);
            if follows_unit {
                self.written_suspend_marker(SuspendMarker::BeforeInlineSuspend, code);
                if result == Ty::Unit {
                    self.written_suspend_marker(SuspendMarker::BeforeSuspendUnitCall, code);
                }
            }
            return;
        }
        self.emit_suspend_marker(SuspendMarker::BeforeSuspend, code);
        if result == Ty::Unit || self.ir.logical_type(e) == Some(Ty::Unit) {
            self.emit_suspend_marker(SuspendMarker::BeforeSuspendUnitCall, code);
        }
    }

    /// Whether `e` is an invoke of an inline lambda parameter that follows one returning `Unit`.
    fn follows_unit_invoke(&self, e: ExprId) -> bool {
        let order = &self.transformed_suspensions.inlined_order;
        order
            .iter()
            .position(|&call| call == e)
            .and_then(|index| index.checked_sub(1))
            .is_some_and(|previous| self.transformed_result(order[previous]) == Some(Ty::Unit))
    }

    /// Whether `e` is an inline call whose body the splice writes into this method: the splice
    /// brackets it after the call's own operands are bound, as kotlinc's `inlineCall` does, so the
    /// caller's stack is not saved ahead of them.
    fn is_spliced_inline_call(&self, e: ExprId) -> bool {
        matches!(
            self.ir.expr(e),
            IrExpr::Call { callee, .. }
                if matches!(&**callee, Callee::Static { inline, .. } if inline.can_inline())
        )
    }

    /// Open suspension point `e`, before its arguments. A block has no invoke to mark: it is the
    /// point from its first instruction.
    pub(super) fn open_transformed_suspension(&mut self, e: ExprId, code: &mut CodeBuilder) {
        if self.transformed_suspensions.results.contains_key(&e)
            && self.is_marked(e)
            && !self.is_spliced_inline_call(e)
        {
            code.inline_call_marker(true);
        }
        if self.is_transformed_block(e) {
            self.emit_suspend_marker(SuspendMarker::BeforeSuspend, code);
            // The primitive's result kind: `Unit`, or a type parameter an inlining call site may
            // bind to `Unit` (`bind_generic_suspend_call_to_unit`).
            if self.transformed_result(e) == Some(Ty::Unit) {
                self.emit_suspend_marker(SuspendMarker::BeforeSuspendUnitCall, code);
            } else if self
                .ir
                .intrinsic_suspension_points
                .get(&e)
                .is_some_and(|point| point.result.non_null().is_ty_param())
            {
                self.emit_suspend_marker(SuspendMarker::BeforeSuspendGenericCall, code);
            }
            // The primitive is an inline function: kotlinc's inliner opens its body with a `nop`.
            code.nop();
        }
    }

    /// Close suspension point `e` after its invoke, leaving the callee's declared result.
    pub(super) fn close_declared_suspension(&mut self, e: ExprId, code: &mut CodeBuilder) {
        self.close_transformed_suspension(e, SuspensionResult::Declared, code);
    }

    /// Close suspension point `e` after its invoke, leaving what `result` asks for of the callee's
    /// erased `Object` result.
    pub(super) fn close_transformed_suspension(
        &mut self,
        e: ExprId,
        leave: SuspensionResult,
        code: &mut CodeBuilder,
    ) {
        let Some(result) = self.transformed_result(e) else {
            return;
        };
        let leave = if self.operand_lines.retained_suspension_result == Some(e) {
            SuspensionResult::Erased
        } else {
            leave
        };
        let block = self.is_transformed_block(e);
        if result == Ty::Nothing {
            code.note_never_returning_call();
        }
        if block && !code.is_dead() {
            // The primitive's body returns its result after the probe: the inliner replaces that
            // return with `nop; goto end` (`MethodInliner.processReturns`).
            code.nop();
            let end = code.new_label();
            code.goto(end);
            code.bind(end);
        }
        if self.is_marked(e) {
            if !self.transformed_suspensions.spliced.contains(&e) {
                self.emit_suspend_marker(SuspendMarker::AfterSuspend, code);
                if let Some(&(value_class, carrier)) =
                    self.transformed_suspensions.resumed_boxes.get(&e)
                {
                    self.unbox_on_resume(value_class, carrier, code);
                }
            }
            if !self.is_spliced_inline_call(e) {
                code.inline_call_marker(false);
            }
        } else if self.transformed_suspensions.kept_for_inlining
            && (result == Ty::Unit || self.follows_unit_invoke(e))
        {
            // The invoke of an inline lambda parameter returning `Unit`, or following one, in a
            // body kept for inlining: the lambda replaces it, and kotlinc marks where its result
            // is on the stack.
            self.written_suspend_marker(SuspendMarker::AfterInlineSuspend, code);
        }
        if block {
            // The block was an inlined body: the line is written afresh after it.
            code.forget_line();
        }
        if let Some(closing) = self
            .transformed_suspensions
            .closing_line_before_cast
            .remove(&e)
        {
            if !code.is_dead() {
                // Locals declared in the branch's own block end before the cast or unboxing the
                // transformer inserts after the call; outer locals stay open past it.
                if self.block_depth > closing.owner_depth {
                    self.close_scope_locals(code, false);
                }
                // A primitive result unboxes through `Number.xxxValue()` on the call's line, so
                // kotlinc writes the conditional's closing line on a `nop` after the unboxing
                // rather than ahead of the `checkcast`.
                if !jvm_declared_ty(&result).is_jvm_scalar() {
                    self.mark_expression_line(closing.owner, closing.line, code);
                    self.operand_lines.omitted_evaluated_result_end = Some(closing.owner);
                }
            }
        }
        if leave == SuspensionResult::Erased {
            return;
        }
        let discarded = leave == SuspensionResult::Discarded;
        // A declaration's initializer marks its line before the cast/pop once an inline suspend
        // call or `suspendCoroutineUninterceptedOrReturn` block left the caller's line forgotten:
        // kotlinc's `visitVariable` marks it there. Anywhere else the next line mark is the
        // consumer's own, or the coroutine transformer's `point_line` when a call (such as
        // unboxing) intervenes before the next line mark.
        let initializer = self.transformed_suspensions.initializer.point == Some(e);
        if initializer && code.line_forgotten() && !discarded {
            if let Some(line) = self.ir.source_line(e) {
                self.mark_expression_line(e, line, code);
            }
        }
        if discarded || jvm_declared_ty(&result) == Ty::Unit {
            // A value class result is the carrier its unboxing left, which kotlinc casts to
            // before dropping it.
            if let Some(&(_, carrier)) = self.transformed_suspensions.resumed_boxes.get(&e) {
                let class = krusty::jvm::names::instanceof_internal_name(
                    super::ir_ty_to_jvm(&carrier).non_null(),
                );
                let class = self.cw.class_ref(&class);
                code.checkcast(class);
            }
            code.pop();
        } else {
            self.coerce_erased_suspension_result(result, code);
        }
    }

    /// Coerce a suspension point's erased `Object` result on the stack to `result`, the callee's
    /// declared result.
    pub(super) fn coerce_erased_suspension_result(&mut self, result: Ty, code: &mut CodeBuilder) {
        let target = jvm_declared_ty(&result);
        if target.is_jvm_scalar() {
            let object = Ty::obj("java/lang/Object");
            unbox_prim_from(
                self.cw,
                code,
                object,
                semantic_scalar_adapter(result, target),
            );
        } else {
            self.coerce_reference_on_stack(Ty::nullable(Ty::obj("kotlin/Any")), result, code);
        }
    }
}

impl Emitter<'_> {
    /// kotlinc's `generateResumePathUnboxing`: the box's unboxing to `carrier`, then a cast to
    /// `Object` that keeps the direct path's type, between the markers. The transformer copies
    /// what precedes the cast to the resume path and deletes the rest.
    fn unbox_on_resume(&mut self, value_class: TypeName, carrier: Ty, code: &mut CodeBuilder) {
        self.emit_suspend_marker(SuspendMarker::BeforeUnboxInlineClass, code);
        super::value_class_adapters::emit_value_class_unbox_adapter(
            self.cw,
            code,
            value_class,
            super::ir_ty_to_jvm(&carrier).non_null(),
            crate::suspend::box_may_be_null(self.ir, value_class, carrier),
        );
        let object = self.cw.class_ref("java/lang/Object");
        code.checkcast(object);
        self.emit_suspend_marker(SuspendMarker::AfterUnboxInlineClass, code);
    }

    /// Arm the emission of a function the transformer takes: its suspension points, and the
    /// `$completion` parameter (value-index `completion`) they pass on, which a suspend lambda has
    /// none of. The completion's slot.
    pub(super) fn arm_transformed_machine(
        &mut self,
        machine: &TransformedMachine,
        completion: Option<u32>,
    ) -> u16 {
        // A suspend lambda is its own continuation, in slot 0: a lambda the method inliner places
        // in its body captures it from there.
        let slot = completion.map_or(0, |completion| {
            let (slot, _) = *self
                .slots
                .get(&completion)
                .expect("a transformed suspend function retains its completion identity");
            slot
        });
        self.continuation_slot = Some(slot);
        self.transformed_suspensions = TransformedSuspensions {
            results: machine
                .suspensions
                .iter()
                .map(|suspension| (suspension.call, suspension.result))
                .collect(),
            resumed_boxes: machine
                .suspensions
                .iter()
                .filter_map(|suspension| Some((suspension.call, suspension.resumed_box?)))
                .collect(),
            fake_continuations: machine.fake_continuations.iter().copied().collect(),
            bound_continuations: HashSet::default(),
            inlined: HashSet::default(),
            spliced: HashSet::default(),
            initializer: DeclaredInitializer::default(),
            closing_line_before_cast: HashMap::default(),
            placed_lambda: false,
            inline_lambda_frames: None,
            kept_for_inlining: false,
            inlined_order: Vec::new(),
            owed_closing_nop: None,
            result_temporaries: HashSet::default(),
        };
        self.suspend_lambda_parameter_reads = machine
            .lambda
            .as_ref()
            .map(|lambda| lambda.parameter_reads.iter().copied().collect())
            .unwrap_or_default();
        slot
    }

    /// Arm the emission of a suspend lambda's placed body: its points are `machine`'s, each passing
    /// a fake continuation, and the lambda's `$completion` is in `slot`. The state to restore once
    /// the body is emitted.
    pub(super) fn arm_placed_suspend_lambda(
        &mut self,
        machine: &TransformedMachine,
        slot: u16,
    ) -> (TransformedSuspensions, Option<u16>) {
        let continuation = self.continuation_slot.replace(slot);
        // The points of the frame the lambda is placed in stay points: a transformer that owns
        // it takes the lambda's suspensions as its own once they are placed.
        let caller = &self.transformed_suspensions;
        let mut results = caller.results.clone();
        results.extend(
            machine
                .suspensions
                .iter()
                .map(|suspension| (suspension.call, suspension.result)),
        );
        let mut resumed_boxes = caller.resumed_boxes.clone();
        resumed_boxes.extend(
            machine
                .suspensions
                .iter()
                .filter_map(|suspension| Some((suspension.call, suspension.resumed_box?))),
        );
        let mut fake_continuations = caller.fake_continuations.clone();
        fake_continuations.extend(machine.fake_continuations.iter().copied());
        let suspensions = std::mem::replace(
            &mut self.transformed_suspensions,
            TransformedSuspensions {
                results,
                resumed_boxes,
                fake_continuations,
                placed_lambda: true,
                ..TransformedSuspensions::default()
            },
        );
        (suspensions, continuation)
    }

    /// Restore what [`Self::arm_placed_suspend_lambda`] returned.
    pub(super) fn disarm_placed_suspend_lambda(
        &mut self,
        (suspensions, continuation): (TransformedSuspensions, Option<u16>),
    ) {
        self.transformed_suspensions = suspensions;
        self.continuation_slot = continuation;
    }

    /// Construct the method's continuation `continuation` on the receiver and `completion` and drop
    /// it, between `InlineMarker.mark(4)` and `mark(5)`: kotlinc opens a `$$forInline` copy of a
    /// method that reads a `crossinline` capture with it, and the transformer that builds the
    /// copy's machine at an inlining call site replaces it with the machine's own.
    pub(super) fn emit_fake_continuation_construction(
        &mut self,
        continuation: &str,
        completion: u16,
        code: &mut CodeBuilder,
    ) {
        self.written_suspend_marker(SuspendMarker::BeforeFakeContinuationConstructorCall, code);
        let class = self.cw.class_ref(continuation);
        code.new_obj(class);
        code.dup();
        super::load(Ty::obj(&self.owner), 0, code);
        super::load(Ty::obj("kotlin/coroutines/Continuation"), completion, code);
        let descriptor = format!("(L{};Lkotlin/coroutines/Continuation;)V", self.owner);
        let constructor = self.cw.methodref(continuation, "<init>", &descriptor);
        code.invokespecial(constructor, 2, 0);
        self.written_suspend_marker(SuspendMarker::AfterFakeContinuationConstructorCall, code);
        code.pop();
    }

    /// Note that `initializer` is read as an inlined suspend function's bound `$completion`.
    pub(super) fn note_bound_continuation(&mut self, declaration: ExprId, initializer: ExprId) {
        if matches!(
            self.ir.debug_local_provenance(declaration),
            Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { depth: 1.. })
        ) {
            self.transformed_suspensions
                .bound_continuations
                .insert(initializer);
        }
    }

    /// Whether `stmts` bind the continuation of a spliced suspend lambda, the lambda's own
    /// parameter beside the operands of its invocation.
    pub(super) fn binds_inlined_suspend_lambda(&self, stmts: &[ExprId]) -> bool {
        stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { .. })
            )
        })
    }

    /// kotlinc's copy of a regenerated object's method keeps the `mark(AFTER_INLINE_SUSPEND)` its
    /// `$$forInline` body wrote after the invoke of an inline suspend lambda returning `Unit`: the
    /// lambda's body replaced the invoke, and the method needs no state machine to consume it.
    pub(super) fn mark_after_inlined_suspend_lambda(
        &mut self,
        block: ExprId,
        code: &mut CodeBuilder,
    ) {
        let returns_unit = self
            .ir
            .logical_type(block)
            .or_else(|| Some(self.value_ty(block)))
            == Some(Ty::Unit);
        if !returns_unit
            || code.is_dead()
            || self.regenerated_inline_template().is_none()
            || self.transformer_owns_method()
        {
            return;
        }
        self.written_suspend_marker(SuspendMarker::AfterInlineSuspend, code);
    }

    /// `InlineMarker.mark(marker)`: the real call in a body kept for inlining (no coroutine
    /// transformer runs over it), and the internal stand-in instruction otherwise.
    fn emit_suspend_marker(&mut self, marker: SuspendMarker, code: &mut CodeBuilder) {
        if self.transformed_suspensions.kept_for_inlining {
            self.written_suspend_marker(marker, code);
        } else {
            code.suspend_marker(marker as i32, self.cw);
        }
    }

    /// `InlineMarker.mark(marker)` as the call the class file holds: no transformer runs over a
    /// body kept for inlining, so nothing else writes its markers out.
    fn written_suspend_marker(&mut self, marker: SuspendMarker, code: &mut CodeBuilder) {
        let (name, descriptor) = CodegenMarker::Mark.method();
        let mark = self.cw.methodref(CodegenMarker::OWNER, name, descriptor);
        code.push_int(marker as i32, self.cw);
        code.invokestatic(mark, 1, 0);
    }

    /// Leave `calls`, points of the machine just armed, unmarked: the body is kept for inlining
    /// and they are invokes of inline lambda parameters.
    ///
    /// kotlinc gives such a template no continuation of its own (`hasContinuation`): it borrows
    /// the caller's, so a `suspendCoroutineUninterceptedOrReturn` block in it is given the
    /// `$completion` it was passed, not a fake continuation for a transformer to replace.
    pub(super) fn leave_inlined_invokes_unmarked(
        &mut self,
        calls: Vec<ExprId>,
        machine: &TransformedMachine,
    ) {
        self.transformed_suspensions.inlined_order = calls.clone();
        self.transformed_suspensions.inlined = calls.into_iter().collect();
        self.transformed_suspensions.kept_for_inlining = true;
        for read in &machine.block_continuations {
            self.transformed_suspensions.fake_continuations.remove(read);
        }
    }

    /// Leave unmarked, while a lambda of a body kept for inlining is emitted, the invokes in
    /// `body` of a captured inline parameter: `captures` are the values the lambda captures, which
    /// its body numbers first. Returns what [`Self::restore_inlined_invokes`] takes back.
    pub(super) fn leave_captured_invokes_unmarked(
        &mut self,
        body: ExprId,
        captures: &[ExprId],
    ) -> Vec<ExprId> {
        if !self.transformed_suspensions.kept_for_inlining {
            return Vec::new();
        }
        let inline_captures: HashSet<u32> = captures
            .iter()
            .enumerate()
            .filter(|(_, &capture)| match self.ir.expr(capture) {
                IrExpr::GetValue(value) => self.is_inline_parameter_value(*value),
                _ => false,
            })
            .filter_map(|(position, _)| u32::try_from(position).ok())
            .collect();
        let mut added = Vec::new();
        let mut pending = vec![body];
        while let Some(expression) = pending.pop() {
            if let IrExpr::InvokeFunction { func, .. } = self.ir.expr(expression) {
                if matches!(self.ir.expr(*func), IrExpr::GetValue(value) if inline_captures.contains(value))
                    && self.transformed_suspensions.inlined.insert(expression)
                {
                    added.push(expression);
                }
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        added
    }

    pub(super) fn restore_inlined_invokes(&mut self, added: Vec<ExprId>) {
        for call in added {
            self.transformed_suspensions.inlined.remove(&call);
        }
    }

    /// Whether `value` of the function being written is one of its inline parameters.
    fn is_inline_parameter_value(&self, value: u32) -> bool {
        self.function.is_some_and(|fid| {
            let receiver = u32::from(!self.ir.functions[fid as usize].is_static);
            value.checked_sub(receiver).and_then(|parameter| {
                let info = self.ir.facts(fid).params.as_ref()?;
                info.expansion_modes.get(parameter as usize)
            }) == Some(&InlineExpansionMode::Splice)
        })
    }

    /// Whether the body is kept for an inlining caller, whose continuation it borrows: see
    /// [`Self::leave_inlined_invokes_unmarked`].
    pub(super) fn borrows_caller_continuation(&self) -> bool {
        self.transformed_suspensions.kept_for_inlining
    }

    /// Whether `e` is an invoke of an inline lambda parameter in a body kept for inlining: the
    /// inlining caller replaces it with the lambda's body, which may suspend, so the operands
    /// below it are held in locals as they are across any other suspension.
    pub(super) fn is_inlined_invoke(&self, e: ExprId) -> bool {
        self.transformed_suspensions.inlined.contains(&e)
    }

    /// Record that call `e` was spliced in place rather than emitted as a real invoke, so it
    /// opened no `BeforeSuspend` marker and must not emit a trailing `AfterSuspend`.
    pub(super) fn note_spliced_suspension_call(&mut self, e: ExprId) {
        self.transformed_suspensions.spliced.insert(e);
    }

    /// Whether suspension point `e` is written between its markers.
    fn is_marked(&self, e: ExprId) -> bool {
        // A call inlined from its callee's compiled body is no suspension point: the body's own
        // calls carry the markers, and the call only hands it the fake continuation.
        !self.transformed_suspensions.inlined.contains(&e)
            && self.ir.compiled_inline_call(e).is_none()
    }

    /// Mark the read of a suspend lambda's parameter from its field, just stored by declaration
    /// `e`, as kotlinc's codegen marks it: the coroutine starts after the last one.
    pub(super) fn mark_suspend_lambda_parameter_read(&mut self, e: ExprId, code: &mut CodeBuilder) {
        if !self.suspend_lambda_parameter_reads.contains(&e) {
            return;
        }
        self.emit_suspend_marker(SuspendMarker::SuspendLambdaParameter, code);
    }
}

/// Ask the class writer to transform the method just added for function `fid`.
pub(super) fn request_transform(
    ir: &IrFile,
    cw: &mut ClassWriter,
    fid: u32,
    method: (&str, &str),
    machine: &TransformedMachine,
    completion_slot: u16,
) {
    let (name, desc) = method;
    cw.request_coroutine_transform(
        name,
        desc,
        CoroutineRequest {
            continuation_class: Some(machine.continuation_class.clone()),
            // kotlinc's transformer opens the machine on the declaration's own line, which an
            // expression body on a later line does not move.
            //
            // A member whose body moved to `$suspendImpl` keeps its declaration's position on
            // the trampoline, so the line comes from there.
            line_number: ir
                .function_position(
                    ir.jvm_suspend_impl_bodies
                        .get(&fid)
                        .map_or(fid, |&(_, declaration)| declaration),
                )
                .header_line()
                .map(|line| line.min(u16::MAX as u32) as u16),
            completion_slot,
            dispatch_receiver: dispatch_receiver(ir, fid).filter(|_| machine.lambda.is_none()),
            suspend_lambda: machine
                .lambda
                .as_ref()
                .map(|lambda| lambda.declared_spill_fields.clone()),
            policy: coroutine_policy(ir),
        },
    );
}

/// The machine shape this file's reference release selects: whether a suspend lambda checks its
/// resumption result once ([`krusty::kotlin_version::Quirk::SuspendLambdaChecksResultInEveryState`]),
/// and whether a tail-call function wraps its callees' continuation (the checked file's
/// `WrapContinuationForTailCallFunctions`).
pub(in crate::ir_emit) fn coroutine_policy(ir: &IrFile) -> CoroutinePolicy {
    CoroutinePolicy {
        lambda_checks_unprotected_result_once: !ir
            .reference
            .has(krusty::kotlin_version::Quirk::SuspendLambdaChecksResultInEveryState),
        wraps_tail_call_continuations: ir.wraps_tail_call_continuations,
    }
}

/// The class a member function's continuation captures as `this$0`, by internal name: a member's
/// own, or, for the `$suspendImpl` a member's body moved to, the receiver it takes first. A named
/// object's `@JvmStatic` member is static and captures none.
fn dispatch_receiver(ir: &IrFile, fid: u32) -> Option<String> {
    let function = &ir.functions[fid as usize];
    let jvm_static = super::jvm_static_members::singleton_static_owner(ir, fid).is_some();
    function
        .dispatch_receiver
        .filter(|_| !function.is_static && !jvm_static)
        .or_else(|| {
            ir.jvm_suspend_impl_bodies
                .get(&fid)
                .map(|(owner, _)| *owner)
        })
        .map(|owner| owner.render())
}

/// What kotlinc's coroutine transformer found, by continuation class, for the classes written so
/// far. Their continuation classes are written after them.
pub(super) type TransformedCoroutines = RefCell<HashMap<String, CoroutineOutcome>>;

impl EmitRun {
    /// Write `class`, transforming the coroutines its methods asked for, and keep what they found.
    /// A method whose saved operand stack cannot be normalized fails the compile.
    pub(super) fn finish_class(&self, class: ClassWriter) -> Vec<u8> {
        self.finish_class_with_attribute_order(class, false)
    }

    pub(super) fn finish_class_with_post_metadata_refs(&self, class: ClassWriter) -> Vec<u8> {
        self.finish_class_with_attribute_order(class, true)
    }

    fn finish_class_with_attribute_order(
        &self,
        mut class: ClassWriter,
        post_metadata_refs: bool,
    ) -> Vec<u8> {
        // A failed method can stop before restoring a valid operand stack. The whole emit pass is
        // discarded once this flag is observed, so do not ask the frame computer to analyze that
        // incomplete class in the meantime. These bytes cannot escape `emit_pass`.
        if self.emission_failed() {
            return Vec::new();
        }
        // A class whose code switches on an enum declares its `$WhenMappings` nested class.
        if let Some(mappings) = self
            .when_mappings
            .borrow()
            .inner_class(&class.internal_name)
        {
            class.add_inner_class(mappings);
        }
        // A class that reads the entries of an enum without `getEntries()` declares its
        // `$EntriesMappings` and `$EntriesIntrinsicMappings` nested classes.
        for mappings in self
            .entries_mappings
            .borrow()
            .inner_classes(&class.internal_name)
        {
            class.add_inner_class(mappings);
        }
        if post_metadata_refs {
            class.intern_post_metadata_attribute_refs();
        }
        let finished = class.finish_with_coroutines();
        for failure in finished.failures {
            self.set_emit_error(failure);
        }
        self.record_transformed_coroutines(finished.coroutines);
        finished.bytes
    }

    /// Keep what the transformation of a finished class found. A body it could not transform
    /// fails the compile: the class written holds no state machine.
    fn record_transformed_coroutines(&self, coroutines: Vec<TransformedCoroutine>) {
        for coroutine in coroutines {
            if let CoroutineOutcome::Failed(reason) = &coroutine.outcome {
                self.set_emit_error(format!("{}: {reason}", coroutine.continuation_class));
            }
            self.transformed_coroutines
                .borrow_mut()
                .insert(coroutine.continuation_class, coroutine.outcome);
        }
    }

    /// What the transformer found for the function continuation class `class` belongs to, when
    /// the transformer built its machine.
    pub(super) fn transformed_coroutine(&self, class: &str) -> Option<CoroutineOutcome> {
        self.transformed_coroutines.borrow().get(class).cloned()
    }
}

/// The continuation class's metadata once the transformer has built the machine: the arrays of
/// its `@DebugMetadata` are the transformer's.
pub(super) fn continuation_metadata(
    lowered: &ContinuationMetadata,
    outcome: &CoroutineOutcome,
) -> Option<ContinuationMetadata> {
    let CoroutineOutcome::StateMachine { debug_metadata, .. } = outcome else {
        return None;
    };
    Some(ContinuationMetadata {
        l: debug_metadata.line_numbers.clone(),
        nl: debug_metadata.next_line_numbers.clone(),
        i: debug_metadata.index_to_label.clone(),
        s: debug_metadata.spilled.clone(),
        n: debug_metadata.local_names.clone(),
        m: debug_metadata.method_name.clone(),
        c: debug_metadata.class_name.clone(),
        v: debug_metadata.version,
        ..lowered.clone()
    })
}

/// Declare the spill fields the transformer's machine stores into, ahead of `result` and `label`
/// as kotlinc declares them.
pub(super) fn add_spill_fields(cw: &mut ClassWriter, outcome: Option<&CoroutineOutcome>) {
    let Some(CoroutineOutcome::StateMachine { fields, .. }) = outcome else {
        return;
    };
    for field in fields {
        cw.add_field_sig(0, &field.name, &field.descriptor, None);
    }
}

/// The continuations of functions with no method of their own, which nothing constructs: a
/// suspend lambda's every call places its body.
pub(super) fn unwritten_continuations(ir: &IrFile, env: &super::EmitEnv) -> HashSet<TypeName> {
    (0..ir.functions.len() as u32)
        .filter(|&function| super::standalone_method_is_elided(ir, function, env))
        .filter_map(|function| env.emit_time_machines.transformed(function))
        .map(|machine| krusty::types::type_name(&machine.continuation_class))
        .collect()
}
