//! Return emission, including the control transfer through active `finally` blocks.

use crate::suspend::SuspendedResultReturn;
use krusty::ir::{ExprId, IrExpr, IrTypeOp};
use krusty::jvm::classfile::CodeBuilder;

use super::frame_map::TempRole;
use super::{emit_return, load, slot_words, store, Emitter};

/// The parts of an abrupt transfer that follow frames it has already left.
pub(super) struct FinalizerTransfer {
    pub(super) survives: bool,
    cuts: Vec<(u64, usize)>,
}

impl FinalizerTransfer {
    /// Start every frame cut where the returned value was spilled: an inlined return becomes that
    /// store, so the frame's locals end there rather than at the first `finally` copy.
    fn begin_cuts_at(&mut self, begin: usize) {
        for (_, start) in &mut self.cuts {
            *start = (*start).min(begin);
        }
    }

    pub(super) fn finish(self, code: &mut CodeBuilder) {
        let end = code.bytes.len();
        for (frame, start) in self.cuts {
            code.exclude_inline_local_range(frame, start..end);
        }
    }
}

impl Emitter<'_> {
    pub(super) fn emit_transfer_finalizers(
        &mut self,
        floor: usize,
        code: &mut CodeBuilder,
    ) -> FinalizerTransfer {
        let mut cuts = Vec::new();
        let survives = self.emit_finalizer_chain(floor, &mut cuts, code);
        FinalizerTransfer { survives, cuts }
    }

    /// Emit the active `finally` bodies down to `floor`, inner to outer, before a control transfer.
    ///
    /// `floor` is how many finalizers the transfer does NOT leave: `0` for a `return`, which leaves
    /// the whole method, and a loop's entry depth for a `break`/`continue`, which leaves only the
    /// `try`s opened inside that loop. The active entry is popped while its body emits, so a
    /// transfer *inside* that finalizer overrides the pending one through this same operation
    /// instead of re-entering the finalizer. Returns whether the original transfer survives.
    fn emit_finalizer_chain(
        &mut self,
        floor: usize,
        cuts: &mut Vec<(u64, usize)>,
        code: &mut CodeBuilder,
    ) -> bool {
        if self.return_finalizers.len() <= floor {
            return true;
        }
        let finalizer = self
            .return_finalizers
            .pop()
            .expect("the stack is longer than the floor");
        // This copy of `finalizer` lies in the middle of its own try's protected region, and of
        // every region nested in it that the transfer has left. Close their open segments ahead of
        // it; the caller reopens once the whole transfer is emitted.
        self.close_left_regions(finalizer, code);
        let first_body_frame = self.finalizer_first_body_frame(finalizer);
        let start = code.bytes.len();
        let left = cuts.len();
        cuts.extend(
            self.open_frames_from(first_body_frame)
                .map(|frame| (frame, start)),
        );
        self.enter_finally_local_gap(finalizer, first_body_frame);
        // A copy run on the way out of an inline frame is the inliner's: it carries its own line
        // numbers, the first one included, and the code around it is numbered as if it were not
        // there.
        let line_around = (cuts.len() > left).then(|| {
            let line = code.current_line();
            code.forget_line();
            line
        });
        self.emit_finalizer_copy(finalizer, code);
        if let Some(line) = line_around {
            code.resume_line(line);
        }
        let finalizer_end = code.bytes.len();
        self.leave_finally_local_gap(finalizer, first_body_frame, start, finalizer_end);
        let survives = if self.discarding_diverges(finalizer) {
            // kotlinc still inlines the outer finalizers behind a diverging one, as dead code its
            // optimizer then deletes. The regions those copies split stay split, at the offset the
            // deleted code collapses to: right behind this copy.
            if let Some(&outermost) = self.return_finalizers.get(floor) {
                self.close_left_regions(outermost, code);
            }
            false
        } else {
            self.emit_finalizer_chain(floor, cuts, code)
        };
        self.return_finalizers.push(finalizer);
        survives
    }

    /// The open inline frames a transfer past a `try` opened at `first_body_frame` leaves.
    fn open_frames_from(&self, first_body_frame: u64) -> impl Iterator<Item = u64> + '_ {
        self.open_locals
            .iter()
            .filter(|local| local.opens_inline_frame)
            .filter_map(|local| local.inline_frame)
            .filter(move |&frame| frame >= first_body_frame)
    }

    /// Whether a return runs a `finally` on its way out of an inline frame. The inliner then writes
    /// the copy, the reload and the return: the return states its line ahead of them, and none of
    /// them states it again.
    fn return_leaves_inline_frame(&mut self) -> bool {
        let Some(&outermost) = self.return_finalizers.first() else {
            return false;
        };
        let first_body_frame = self.finalizer_first_body_frame(outermost);
        self.open_frames_from(first_body_frame).next().is_some()
    }

    /// A suspend result a return reshapes (see [`SuspendedResultReturn`]): the callee's
    /// `COROUTINE_SUSPENDED` is returned as is (`dup; getCOROUTINE_SUSPENDED; if_acmpne; areturn`),
    /// and any other result is replaced by what the caller's `return` then returns.
    fn emit_suspended_result_return(
        &mut self,
        result: SuspendedResultReturn,
        code: &mut CodeBuilder,
    ) {
        let resumed = code.new_label();
        code.dup();
        let suspended = self.cw.methodref(
            "kotlin/coroutines/intrinsics/IntrinsicsKt",
            "getCOROUTINE_SUSPENDED",
            "()Ljava/lang/Object;",
        );
        code.invokestatic(suspended, 0, 1);
        code.if_acmpne(resumed);
        code.areturn();
        self.bind(resumed, code);
        match result {
            SuspendedResultReturn::Unit => {
                code.pop();
                let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                code.getstatic(unit, 1);
            }
            SuspendedResultReturn::ValueClassBox {
                classifier,
                carrier,
                nullable,
            } => {
                let carrier = super::ir_ty_to_jvm(&carrier);
                if carrier.obj_internal().is_some() || carrier.is_array() {
                    let class = krusty::jvm::names::instanceof_internal_name(carrier);
                    let class = self.cw.class_ref(&class);
                    code.checkcast(class);
                }
                let owner = classifier.render();
                let descriptor = format!(
                    "({})L{owner};",
                    krusty::jvm::names::type_descriptor(carrier.non_null())
                );
                let box_impl = self.cw.methodref(&owner, "box-impl", &descriptor);
                if nullable {
                    // A nullable value class's `null` is its carrier's, which `box-impl` rejects.
                    let null_case = code.new_label();
                    let boxed = code.new_label();
                    code.dup();
                    code.ifnull(null_case);
                    code.invokestatic(box_impl, 1, 1);
                    code.goto(boxed);
                    code.bind(null_case);
                    code.pop();
                    code.aconst_null();
                    code.bind(boxed);
                } else {
                    code.invokestatic(box_impl, 1, 1);
                }
            }
            SuspendedResultReturn::ValueClassCarrier { carrier } => {
                let cast = self
                    .cw
                    .class_ref(&krusty::jvm::names::instanceof_internal_name(carrier));
                code.checkcast(cast);
            }
        }
    }

    /// Whether a returned value is the no-result completion, possibly under the implicit coercion
    /// to the callable's boxed result that wraps every returned value.
    fn completes_without_result(&self, mut value: ExprId) -> bool {
        loop {
            match self.ir.expr(value) {
                IrExpr::NoResult => return true,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => value = *arg,
                _ => return false,
            }
        }
    }

    /// Whether a returned value is the `Unit` object, possibly under the implicit coercion to the
    /// callable's boxed result.
    fn is_unit_instance(&self, mut value: ExprId) -> bool {
        loop {
            match self.ir.expr(value) {
                IrExpr::UnitInstance => return true,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => value = *arg,
                _ => return false,
            }
        }
    }

    pub(super) fn emit_return_node(
        &mut self,
        returned: ExprId,
        value: Option<ExprId>,
        code: &mut CodeBuilder,
    ) {
        // kotlinc's `setExtraLineNumberForVoidReturningFunction`: a body that falls off its end
        // writes a `nop` on the closing line before the return materializes its value;
        // `RedundantNops` removes it on optimized methods whenever it shares that line with another
        // instruction, while mandatory-only methods (`$$forInline` copies and suspend lambdas inside
        // `inline` functions) and debug-range boundaries retain it.
        // An inlined expansion that ended on its own closing `nop` keeps the `Unit` it produced
        // under that line; the return takes its line at the physical return after it.
        // A method with its own state machine has no discarded `Unit` to leave the pair: the
        // transformer took it, so the expansion ends on the `nop` alone.
        let after_frame_nop = code.ends_on_discarded_unit_after_anchor_nop()
            || (self.transformer_owns_method()
                && self.owes_closing_nop(code)
                && value.is_some_and(|value| matches!(self.ir.expr(value), IrExpr::UnitInstance)));
        let fallthrough_line = self.ir.fallthrough_return_line(returned);
        let deferred_line = fallthrough_line
            .or_else(|| value.and_then(|value| self.ir.source_line(value)))
            .filter(|_| after_frame_nop);
        // The closing line's `nop` follows its mark ahead of the value, which then carries the
        // return's own line at the physical return.
        self.pay_closing_nop(code);
        // The coroutine transformer removes the closing line kotlinc writes ahead of a join that
        // only a branch reaches, when the code falling into that mark ended on a suspension
        // point that never returns.
        let line_removed = code.just_joined_after_never_returning_call();
        if let Some(line) = fallthrough_line.filter(|_| !after_frame_nop) {
            if !line_removed {
                code.mark_line(line);
            }
            code.nop();
        }
        let Some(value) = value else {
            // A void `return` emits nothing of its own, so with a finalizer active its line would
            // otherwise be claimed by the finalizer's first instruction. kotlinc anchors it on a
            // `nop` ahead of the transfer and restores it again at the physical return, exactly as
            // a value return's own expression and reload do.
            if !self.return_finalizers.is_empty() {
                self.mark_return(returned, code);
                code.nop();
            }
            // The return marks its line after the finalizers even when one of them leaves no way
            // back: kotlinc generates the dead return, and its mark still moves the mapper.
            let inliner_returns = self.return_leaves_inline_frame();
            let transfer = self.emit_transfer_finalizers(0, code);
            if !inliner_returns {
                self.mark_return(returned, code);
            }
            if transfer.survives {
                code.ret_void();
            }
            transfer.finish(code);
            self.reopen_finally_segments(code);
            return;
        };
        let ret = self.ret;
        // A completion that is no value of the body's own takes the return's line itself.
        let completes_without_result = self.completes_without_result(value);
        // The `Unit` a bare `return` of a suspend function loads is a value of the return's own
        // offsets, so kotlinc marks the return's line at that load rather than at the return.
        // An expression body's implicit return is not a bare one: its line is the body's end.
        let unit_of_bare_return = fallthrough_line.is_none()
            && self.ir.implicit_return_end_line(returned).is_none()
            && ret != krusty::types::Ty::Unit
            && self.is_unit_instance(value);
        if completes_without_result || unit_of_bare_return {
            self.mark_return(returned, code);
        }
        // `visitReturn` marks its line once the value is on the stack.
        if ret == krusty::types::Ty::Unit {
            // A void function's `return <Unit expression>` evaluates that expression as a
            // statement: kotlinc leaves nothing of its value on the stack.
            self.emit_discarding(value, code);
        } else {
            self.emit_returned_value(value, ret, code);
        }
        // `return <diverging>` has already transferred control and must not grow dead bytecode.
        if self.diverges(value) {
            return;
        }
        if let Some(&result) = self.suspended_result_returns.get(&returned) {
            self.emit_suspended_result_return(result, code);
        }
        if let Some(line) = deferred_line {
            code.mark_line(line);
        }
        let inliner_returns = self.return_leaves_inline_frame();
        if !completes_without_result && inliner_returns {
            self.mark_return(returned, code);
        }
        let transfer = self.emit_finalizers_before_return(code);
        // The cleanup an inlined call carries ends under that call's line: the return states no
        // line of its own after it.
        let through_inlined_cleanup = self.returns_through_inlined_cleanup();
        // A finalizer moves the line, so the return restores its own before the physical return.
        let restores_line = !completes_without_result
            && (!unit_of_bare_return || !self.return_finalizers.is_empty())
            && !inliner_returns
            && !through_inlined_cleanup;
        if restores_line {
            self.mark_return(returned, code);
        }
        if transfer.survives {
            emit_return(ret, code);
        }
        transfer.finish(code);
        self.reopen_finally_segments(code);
        // kotlinc still states the return's line once the cleanup is behind it, in the code that
        // follows the return; the dead-code pass leaves that line where reachable code resumes.
        if !completes_without_result && through_inlined_cleanup {
            let kept = code.set_kept_dead_lines(true);
            self.mark_return(returned, code);
            code.set_kept_dead_lines(kept);
            code.keep_dead_lines_after_cleanup();
        }
    }

    /// Whether a `finally` an inlined call brought along is active here.
    fn returns_through_inlined_cleanup(&self) -> bool {
        self.return_finalizers
            .iter()
            .any(|finalizer| self.inlined_finalizer_lines.contains_key(finalizer))
    }

    /// Run every active `finally` ahead of a return of the function's value, which is on the stack;
    /// returns whether the return survives them. The caller writes the return and then reopens
    /// the protected regions ([`Self::reopen_finally_segments`]). A lambda's non-local return
    /// inlined from a body's node takes the same path (kotlinc's `generateAndInsertFinallyBlocks`).
    pub(super) fn emit_finalizers_before_return(
        &mut self,
        code: &mut CodeBuilder,
    ) -> FinalizerTransfer {
        self.emit_finalizers_with_value(self.ret, 0, code)
    }

    /// Run the active `finally` blocks down to `floor` ([`Self::emit_transfer_finalizers`]) ahead
    /// of a transfer that carries a value of type `ret` on the stack: a return of the function's
    /// value, or of a return frame's result out of a lambda node.
    pub(super) fn emit_finalizers_with_value(
        &mut self,
        ret: krusty::types::Ty,
        floor: usize,
        code: &mut CodeBuilder,
    ) -> FinalizerTransfer {
        if self.return_finalizers.len() <= floor || slot_words(ret) == 0 {
            return self.emit_transfer_finalizers(floor, code);
        }
        // Kotlin evaluates the return expression before `finally`. Spill that value so arbitrary
        // branchy finalizers run on an empty operand stack, then reload it only if none overrides.
        // kotlinc's `generateFinallyBlocksIfNeeded` enters the spill as a temporary HERE, above
        // every local in scope at the `return`, so the finalizer copies declare their locals above
        // it, and leaves it after the reload.
        //
        // The pending return value is initialized before every active `finally` and remains live
        // until the finalizer chain either completes or overrides the transfer, so any branch or
        // handler frame recorded while a finalizer is emitted must type it: the lease does that.
        let temp = self.frame.enter_temp(TempRole::ReturnValue, ret);
        let slot = temp.slot();
        // A `finally` an inlined call brought along runs under that call's line, and kotlinc
        // marks that line at the instruction spilling the value ahead of it.
        let inlined_cleanup_line = self
            .return_finalizers
            .last()
            .and_then(|finalizer| self.inlined_finalizer_lines.get(finalizer))
            .copied();
        let spill = code.bytes.len();
        if let Some(line) = inlined_cleanup_line {
            code.mark_line(line);
        }
        store(ret, slot, code);
        let parked = self.lease_frame_temporary(temp, ret);
        let mut transfer = self.emit_transfer_finalizers(floor, code);
        // The frames the return leaves end at the spill, which belongs to the code around them.
        transfer.begin_cuts_at(spill);
        if transfer.survives {
            load(ret, slot, code);
        }
        self.release_temporary(parked);
        transfer
    }
}
