//! `try` / `catch` / `finally` emission, and the protected regions it maintains.
//!
//! A `try`'s protected region covers everything lexically inside it EXCEPT the inlined copies of its
//! own `finally`. Kotlin runs that finalizer whenever control leaves the `try`, so a copy is emitted
//! on the normal path, in each catch, in the catch-all handler, and at every `return`, `break` and
//! `continue` that leaves it. Each copy has to fall outside the region it belongs to, or an
//! exception raised while the finalizer runs would re-enter its own handler and run it twice.
//!
//! The region is therefore an accumulator rather than one range: a control transfer closes the open
//! segment ahead of the copy it is about to run and opens a fresh one once the transfer is emitted.
//! The same gap opens in every `try` nested inside the one whose finalizer runs, a catch-only one
//! included (kotlinc's KT-31923 rule): the transfer has already left those `try`s, so a throw from
//! the copy must not reach their catches either.

use krusty::ir::{value_tails, ExprId, IrExpr, IrTypeOp};
use krusty::jvm::classfile::{CodeBuilder, Label};
use krusty::types::Ty;

use super::frame_map::{FrameKey, TempRole, TempSlot};
use super::{discard, ir_ty_to_jvm, load, local_variable_desc, slot_words, store, Emitter};

/// The operands of an IR `try` being emitted, as `IrExpr::Try` holds them.
pub(super) struct TryParts<'a> {
    pub(super) body: u32,
    pub(super) catches: &'a [krusty::ir::IrCatch],
    pub(super) finally: Option<u32>,
    pub(super) result: Ty,
}

/// One `try`'s protected region while it is being emitted.
///
/// The region covers everything lexically inside the `try` EXCEPT the finalizer copies a transfer
/// out of it inlines: its own finalizer's, and those of every enclosing `try` the transfer leaves
/// once it has left this one. A `return` out of the body inlines such a copy in the middle of the
/// region, so the open segment is closed ahead of it and a fresh one opened once the whole `return`
/// has been emitted — which is usually empty, because a `return` ends its enclosing scope.
///
/// A `try` without a `finally` has a region too, for its typed catches: it lives only while its
/// body is emitted. An enclosing `try`'s region is unaffected by a nested finalizer copy that does
/// not leave it: that copy is ordinary code as far as the outer region is concerned.
#[derive(Default)]
pub(super) struct FinallyLocalState {
    enclosing: Vec<u32>,
    active_gaps: u32,
    gaps: Vec<std::ops::Range<u16>>,
}

impl FinallyLocalState {
    pub(super) fn new(enclosing: &[u32]) -> Self {
        Self {
            enclosing: enclosing.to_vec(),
            active_gaps: 0,
            gaps: Vec::new(),
        }
    }

    pub(super) fn enter(
        &mut self,
        finalizer: u32,
        inline_frame: Option<u64>,
        first_body_frame: u64,
    ) {
        if self.enclosing.contains(&finalizer)
            && inline_frame.is_none_or(|frame| frame < first_body_frame)
        {
            self.active_gaps += 1;
        }
    }

    pub(super) fn leave(
        &mut self,
        finalizer: u32,
        inline_frame: Option<u64>,
        first_body_frame: u64,
        gap: Option<std::ops::Range<u16>>,
    ) {
        if self.enclosing.contains(&finalizer)
            && inline_frame.is_none_or(|frame| frame < first_body_frame)
        {
            self.active_gaps -= 1;
            if self.active_gaps == 0 {
                if let Some(gap) = gap {
                    self.gaps.push(gap);
                }
            }
        }
    }

    pub(super) fn split(
        &self,
        start: u16,
        length: Option<u16>,
        code_len: usize,
    ) -> Vec<(u16, Option<u16>)> {
        split_local_range(start, length, code_len, &self.gaps)
    }
}

/// Split a local variable's `[start, end)` range around inlined `finally` copies, keeping
/// consecutive non-empty segments and preserving an unsplit zero-length entry when `gaps` is empty.
pub(super) fn split_local_range(
    start: u16,
    length: Option<u16>,
    code_len: usize,
    gaps: &[std::ops::Range<u16>],
) -> Vec<(u16, Option<u16>)> {
    if gaps.is_empty() {
        return vec![(start, length)];
    }
    let end = length.map_or_else(
        || code_len.min(u16::MAX as usize) as u16,
        |len| start.saturating_add(len),
    );
    let mut cursor = start;
    let mut segments = Vec::new();
    for gap in gaps {
        if gap.start >= gap.end || gap.end <= cursor {
            continue;
        }
        if gap.start >= end {
            break;
        }
        if cursor < gap.start {
            segments.push((cursor, Some(gap.start - cursor)));
        }
        cursor = cursor.max(gap.end);
    }
    if cursor < end {
        segments.push((cursor, length.map(|_| end - cursor)));
    }
    segments
}

pub(super) struct ProtectedRegion {
    /// The exact finalizer this region belongs to, if the `try` has one; regions are matched by IR
    /// identity, never by nesting depth, so a `return` closes the region of the finalizer it is
    /// actually running.
    finalizer: Option<u32>,
    /// Frames opened at or after this identity are inside the protected body.
    first_body_frame: u64,
    /// Segments closed so far.
    segments: Vec<(Label, Label)>,
    /// Start of the segment currently open, if one is.
    open: Option<Label>,
    /// Active catch parameters whose bodies are currently being emitted under this region.
    open_catches: Vec<(Option<u64>, FinallyLocalState)>,
}

impl Emitter<'_> {
    /// The region of an ACTIVE finalizer. Presence is an invariant, not a condition: `emit_try`
    /// pushes the region and the finalizer together and takes the region back only after the last
    /// catch body has popped it, so every finalizer reachable by a transfer has one.
    fn finally_region(&mut self, finalizer: u32) -> usize {
        self.protected_regions
            .iter()
            .rposition(|region| region.finalizer == Some(finalizer))
            .expect("an active finalizer owns a protected region")
    }

    pub(super) fn finalizer_first_body_frame(&mut self, finalizer: u32) -> u64 {
        let index = self.finally_region(finalizer);
        self.protected_regions[index].first_body_frame
    }

    /// Start a protected segment in region `index` at the current offset, unless one is open.
    fn open_region_segment(&mut self, index: usize, code: &mut CodeBuilder) {
        if self.protected_regions[index].open.is_some() {
            return;
        }
        let label = code.new_label();
        self.protected_regions[index].open = Some(label);
        self.bind(label, code);
    }

    /// End region `index`'s open segment at the current offset. A segment that turns out to be
    /// empty is dropped when the table is resolved: an empty range protects nothing, and kotlinc
    /// emits no entry for one.
    fn close_region_segment(&mut self, index: usize, code: &mut CodeBuilder) {
        let Some(start) = self.protected_regions[index].open.take() else {
            return;
        };
        let label = code.new_label();
        self.protected_regions[index].segments.push((start, label));
        self.bind(label, code);
    }

    /// Start a protected segment for `finalizer` at the current offset. Whether one is already open
    /// is the only conditional part: a transfer that runs no finalizer leaves the segment as it is.
    pub(super) fn open_finally_segment(&mut self, finalizer: u32, code: &mut CodeBuilder) {
        let index = self.finally_region(finalizer);
        self.open_region_segment(index, code);
    }

    /// End `finalizer`'s open protected segment at the current offset.
    pub(super) fn close_finally_segment(&mut self, finalizer: u32, code: &mut CodeBuilder) {
        let index = self.finally_region(finalizer);
        self.close_region_segment(index, code);
    }

    /// Enter a `finally` local-gap scope (`ExpressionCodegen.localGapScope`): locals and catch
    /// parameters strictly inside the `try` owning `finalizer` pause gap recording while nested
    /// outer finalizer copies run inside `finalizer`.
    pub(super) fn enter_finally_local_gap(&mut self, finalizer: u32, first_body_frame: u64) {
        for local in &mut self.open_locals {
            if !local.opens_inline_frame {
                local
                    .finally
                    .enter(finalizer, local.inline_frame, first_body_frame);
            }
        }
        for region in &mut self.protected_regions {
            for (inline_frame, state) in &mut region.open_catches {
                state.enter(finalizer, *inline_frame, first_body_frame);
            }
        }
    }

    /// Leave a `finally` local-gap scope (`splitLocalVariableRangesByFinallyBlocks`): record
    /// `start..end` on every eligible local or catch parameter whose `active_local_gaps` drops to
    /// zero.
    pub(super) fn leave_finally_local_gap(
        &mut self,
        finalizer: u32,
        first_body_frame: u64,
        start: usize,
        end: usize,
    ) {
        let gap = match (u16::try_from(start), u16::try_from(end)) {
            (Ok(s), Ok(e)) if s < e => Some(s..e),
            _ => None,
        };
        for local in &mut self.open_locals {
            if !local.opens_inline_frame {
                local
                    .finally
                    .leave(finalizer, local.inline_frame, first_body_frame, gap.clone());
            }
        }
        for region in &mut self.protected_regions {
            for (inline_frame, state) in &mut region.open_catches {
                state.leave(finalizer, *inline_frame, first_body_frame, gap.clone());
            }
        }
    }

    /// Emit one copy of a `finally` body. An `inline` function brackets it with
    /// `InlineMarker.finallyStart(depth)` and `finallyEnd(depth)`, where `depth` counts this copy.
    pub(super) fn emit_finalizer_copy(&mut self, finalizer: u32, code: &mut CodeBuilder) {
        if self.finally_markers {
            self.finally_marker_depth = self
                .finally_marker_depth
                .checked_add(1)
                .expect("finally marker nesting exceeds u32");
            self.mark_finally(true, code);
        }
        let cursor = self.frame.hold_floating();
        self.emit(finalizer, code);
        self.frame.release_floating(cursor);
        if self.finally_markers {
            // kotlinc has no dead end marker after a finalizer that returns, throws, breaks, or
            // continues. Apart from matching its marker contract, omitting that instruction keeps
            // an unreachable call from requiring a verifier frame of its own.
            if !self.discarding_diverges(finalizer) {
                self.mark_finally(false, code);
            }
            self.finally_marker_depth = self
                .finally_marker_depth
                .checked_sub(1)
                .expect("finally marker nesting underflow");
        }
    }

    /// The copy of `finalizer` kotlinc's `genTry` emits after a `try` body or catch body that
    /// cannot complete normally. It is unreachable, so none of its code is written, but its line
    /// numbers and the closing line of its jump stay in effect for the catch-all handler that
    /// follows: an entry the handler would repeat is not written again, and the copy's last line
    /// survives as kotlinc's dead-code pass leaves it (see `CodeBuilder::begin_kept_dead_lines`).
    /// kotlinc closes the copy with its jump past the handlers even when the finalizer itself
    /// cannot complete, so that jump's line is marked in either case. A suspension in the copy is
    /// not a state of the coroutine machine: kotlinc builds its states once dead code is gone, and
    /// a state opened here would have no position in the finished bytecode.
    fn emit_dead_finalizer_copy(&mut self, finalizer: u32, code: &mut CodeBuilder) {
        if code.can_fall_through() {
            return;
        }
        let suspensions = std::mem::take(&mut self.machine_suspensions);
        code.begin_kept_dead_lines();
        self.emit_finalizer_copy(finalizer, code);
        self.mark_block_exit(finalizer, code);
        code.end_kept_dead_lines();
        self.machine_suspensions = suspensions;
    }

    fn mark_finally(&mut self, start: bool, code: &mut CodeBuilder) {
        let depth = i32::try_from(self.finally_marker_depth)
            .expect("finally marker nesting exceeds the JVM Int argument");
        code.push_int(depth, self.cw);
        let name = if start { "finallyStart" } else { "finallyEnd" };
        let method = self
            .cw
            .methodref("kotlin/jvm/internal/InlineMarker", name, "(I)V");
        code.invokestatic(method, 1, 0);
    }

    /// End the open segments a transfer leaves ahead of the copy of `finalizer` it is about to
    /// inline: that finalizer's own, and those of every `try` nested inside its `try`. A nested
    /// region that is not open — a finalizer's whose copy the transfer already ran, or one whose
    /// `try` is emitting its normal-path copy — is left as it is.
    pub(super) fn close_left_regions(&mut self, finalizer: u32, code: &mut CodeBuilder) {
        let outermost = self.finally_region(finalizer);
        for index in outermost..self.protected_regions.len() {
            self.close_region_segment(index, code);
        }
    }

    /// Reopen every active region a control transfer closed. Called once the transfer is fully
    /// emitted, so the copies of every finalizer it ran are outside the regions it left. A
    /// finalizer's region is active while its finalizer is (its body and catch bodies); a
    /// catch-only region is active for as long as it exists.
    pub(super) fn reopen_finally_segments(&mut self, code: &mut CodeBuilder) {
        for index in 0..self.protected_regions.len() {
            let active = self.protected_regions[index]
                .finalizer
                .is_none_or(|finalizer| self.return_finalizers.contains(&finalizer));
            if active {
                self.open_region_segment(index, code);
            }
        }
    }

    /// The segments of `finalizer`'s region, closed at the current offset.
    fn take_finally_region(
        &mut self,
        finalizer: u32,
        code: &mut CodeBuilder,
    ) -> Vec<(Label, Label)> {
        self.close_finally_segment(finalizer, code);
        let index = self.finally_region(finalizer);
        self.protected_regions.remove(index).segments
    }

    /// The type a `try` leaves on the stack. A spliced inline lambda has a value even when its
    /// semantic type is `Unit`: kotlinc parks `Unit.INSTANCE` across `finally` and only discards it
    /// at the landing, so every consumer of such a `try` sees that reference. This is a JVM
    /// representation choice over the semantic `try` result recorded by common IR.
    pub(super) fn try_physical_result(
        &self,
        expression: u32,
        result: krusty::types::Ty,
    ) -> krusty::types::Ty {
        if self.ir.inline_cleanup_results.contains(&expression) {
            krusty::types::stored_value_ty(result)
        } else {
            result
        }
    }

    /// The expression under any implicit coercions wrapped around it.
    pub(super) fn without_implicit_coercions(&self, mut expression: u32) -> u32 {
        while let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.ir.expr(expression)
        {
            expression = *arg;
        }
        expression
    }

    /// A discarded typed try still materializes its branches at the try's result type before
    /// dropping the result. A function invocation or generic call can require a checkcast or an
    /// unbox inside the protected region, even though its result never reaches a local slot.
    fn emit_discarded_try_branch(
        &mut self,
        branch: u32,
        result: Ty,
        diverges: bool,
        code: &mut CodeBuilder,
    ) {
        if !diverges
            && !matches!(result, Ty::Unit | Ty::Nothing)
            && !super::jvm_is_erased_top(result)
        {
            let mut tails = Vec::new();
            value_tails(&self.ir.exprs, branch, &mut tails);
            if tails.into_iter().any(|tail| {
                matches!(
                    self.ir.expr(tail),
                    IrExpr::InvokeFunction { ret, .. } if !matches!(*ret, Ty::Unit | Ty::Nothing)
                ) || self.erased_reference_result(tail).is_some()
                    || self.unboxes_erased_call_result(tail)
                    || self
                        .transformed_result(self.without_implicit_coercions(tail))
                        .is_some()
            }) {
                let physical = self.emit_consumed_operand(branch, code);
                if !code.is_dead() {
                    self.adapt_physical_operand_for(branch, physical, result, code);
                    discard(result, code);
                }
                return;
            }
        }
        if !diverges && self.emit_try_statement_block(branch, code) {
            return;
        }
        if diverges && !self.discarding_diverges(branch) {
            // A branch typed `Nothing` through a generic call is an erased value call; only the
            // value form closes it with `KotlinNothingValueException`. Emitting it as a
            // statement falls through into whatever follows the branch.
            self.emit_value(branch, code);
            return;
        }
        self.emit(branch, code);
    }

    /// Whether `tail` reads a generic call's erased reference slot as a scalar.
    fn unboxes_erased_call_result(&self, tail: ExprId) -> bool {
        matches!(
            self.ir.expr(tail),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if self.is_call_result_boundary(tail, *arg)
                && self.ir.physical_type(*arg).is_some_and(|slot| ir_ty_to_jvm(&slot).is_reference())
                && !ir_ty_to_jvm(&self.value_ty(tail)).is_reference()
        )
    }

    /// Materialize a protected branch in the slot shared by the body and its handlers.
    fn emit_try_result(&mut self, branch: u32, result: Ty, code: &mut CodeBuilder) {
        self.emit_value(branch, code);
        let source = self.value_ty(branch);
        // Kotlin materializes a null branch from Object before storing it in the typed local.
        let source = if source == Ty::Null && result.is_reference() {
            Ty::obj_name(krusty::types::wk::java_object())
        } else {
            source
        };
        self.adapt_physical_operand_for(branch, source, result, code);
        self.cast_reified_branch(branch, result, code);
    }

    /// `try { body } catch (v: E) { … } …` (no `finally`). The body value (and each catch value) is
    /// stored into a result temp, then loaded at the merge — mirroring kotlinc. The protected region
    /// covers the body+store; each catch is an exception-table handler whose frame has the caught
    /// exception on the stack and the pre-`try` locals (the result temp/catch var read as `top`
    /// there, since an exception may occur before they are assigned).
    pub(super) fn emit_try(
        &mut self,
        expression: u32,
        parts: TryParts<'_>,
        discarded: bool,
        code: &mut CodeBuilder,
    ) {
        let TryParts {
            body,
            catches,
            finally,
            result,
        } = parts;
        let inline_cleanup_result = self.ir.inline_cleanup_results.contains(&expression);
        let physical_result = self.try_physical_result(expression, result);
        let rt = ir_ty_to_jvm(&physical_result);
        // A typed join containing a void signature-polymorphic call must still receive Unit
        // from that path. Other discarded branches can be emitted directly as statements.
        let is_stmt = !inline_cleanup_result
            && (matches!(rt, Ty::Unit | Ty::Nothing)
                || (discarded && !self.ends_in_polymorphic_call(expression)));
        // A `finally` that diverges (`finally { throw }`) never falls through to `after`.
        let fin_diverges = finally.is_some_and(|f| self.discarding_diverges(f));

        let start = code.new_label();
        let end = code.new_label();
        let after = code.new_label();
        let entry_stack = code.stack_snapshot();
        let saves_stack = !code.is_dead() && entry_stack.height() != 0;

        // kotlinc opens every protected region with a `nop` carrying the `try` keyword's line, so the
        // region starts at an instruction of its own rather than sharing the body's first one. The
        // exception table's `from` is that `nop`. `visitTry` marks the line before `saveStackBeforeTry`
        // and its region's start label is bound, so that label stands right before the `nop`, with
        // the save stores ahead of the protected region and the restores inside `try` and `catch`.
        self.write_start_site(expression, crate::line_numbers::visit_try, code);
        if saves_stack {
            code.save_stack_before_try();
        }
        self.bind(start, code);
        code.nop();
        if saves_stack {
            code.restore_stack_in_try_catch();
        }
        let body_diverges = if is_stmt {
            self.discarding_diverges(body)
        } else {
            self.diverges(body)
        };
        let exceptions_before = code.exception_count();
        self.protected_regions.push(ProtectedRegion {
            finalizer: finally,
            first_body_frame: self.next_inline_frame_identity,
            segments: Vec::new(),
            open: Some(start),
            open_catches: Vec::new(),
        });
        if let Some(finalizer) = finally {
            self.return_finalizers.push(finalizer);
            if inline_cleanup_result {
                if let Some(line) = self.expression_start_line(expression) {
                    self.inlined_finalizer_lines.insert(finalizer, line);
                }
            }
        }
        let stores_body = !is_stmt && !body_diverges;
        // A diverging body stores nothing. The result temporary, when one is entered below, only
        // reserves its slot for the handlers. The size here is the frame before the body, so a
        // local the body leaves can be told apart from a value the body keeps, such as an
        // inline-return result.
        let frame_at_body = self.frame.size();
        if stores_body {
            self.emit_try_result(body, rt, code);
        } else {
            self.emit_discarded_try_branch(body, rt, body_diverges, code);
        }
        // kotlinc's `visitTryWithInfo` enters a result temporary for every non-`Unit` `try`
        // once the body is emitted, in the slot the body's locals have just left, so the catch
        // parameters sit above it. A `Nothing` one's is a `java/lang/Void` nothing stores. The
        // store after a diverging body is dead and is not emitted; when that index was never
        // written, the unused-slot pass closes the gap and the catch reuses it. A local the body
        // left, or a return spill stored into the same index, keeps the slot. A value-producing
        // `try` whose body or any catch completes normally always enters its `TryResult` temporary;
        // only a discarded or all-diverging `try` skips the phantom slot reservation when an
        // inline-return result already occupies the slot above `frame_at_body`. A `Unit` `try`
        // does not enter one.
        let stores_any_branch =
            stores_body || (!is_stmt && catches.iter().any(|c| !self.diverges(c.body)));
        let result_temp = (stores_any_branch
            || (rt != Ty::Unit && self.frame.size() <= frame_at_body))
            .then(|| {
                let temp_ty = if rt == Ty::Nothing {
                    Ty::obj("java/lang/Void")
                } else {
                    rt
                };
                self.frame.enter_temp(TempRole::TryResult, temp_ty)
            });
        let result_slot = result_temp
            .as_ref()
            .filter(|_| !is_stmt)
            .map(TempSlot::slot);
        if stores_body {
            // The result store follows the inlined lambda's body in the copied cleanup body.
            // kotlinc's inliner writes the line of the lambda's invocation there, as copied
            // lines are, without the mapper: the call's line, which the `@InlineOnly` body maps
            // every line to. A lambda whose value closes on that line already left it on the
            // `nop` that anchors its frame's end, which the cleanup removes onto this store.
            if inline_cleanup_result {
                if let Some(line) = self.expression_start_line(expression) {
                    let line = line.min(u32::from(u16::MAX)) as u16;
                    if !code.line_anchored_by_trailing_nop(line)
                        && !code.line_marked_at_cursor(line)
                    {
                        code.inlined_line(line);
                    }
                }
            }
            store(rt, result_slot.unwrap(), code);
        }
        if let Some(finalizer) = finally {
            self.return_finalizers.pop();
            // The normal-path copy of this finalizer is emitted next and must lie outside its own
            // region.
            self.close_finally_segment(finalizer, code);
        }
        self.bind(end, code);
        // Typed catches guard only the try BODY. When a transfer out of the body has inlined this
        // try's finalizer, or an enclosing one, the body is split into segments around that copy
        // just like the catch-all region below. Snapshot the body-only segments now: catch bodies
        // are appended to the active finally region later, but must never be guarded by their
        // sibling typed catches. A catch-only region ends here: its catch bodies lie outside it.
        let typed_catch_ranges = if let Some(finalizer) = finally {
            let index = self.finally_region(finalizer);
            self.protected_regions[index].segments.clone()
        } else {
            let index = self.protected_regions.len() - 1;
            self.close_region_segment(index, code);
            self.protected_regions
                .pop()
                .expect("a catch-only try's region is the innermost one at its body's end")
                .segments
        };
        let mut after_reachable = false;
        if !body_diverges && !code.is_dead() {
            if let Some(f) = finally {
                // The result has just been stored and is loaded again at `after`, so it is live
                // across the finalizer inlined here. A finalizer that introduces control flow — a
                // nested `try`, a `when`, a null-safe call — must type it in each of them, or the
                // merge at `after`, which does type it, is rejected as inconsistent. The lease ends
                // with this copy: the handler copies below are reached on edges that never stored it.
                let parked = result_slot.map(|slot| self.lease_temporary(slot, rt));
                self.emit_finalizer_copy(f, code);
                if inline_cleanup_result && !fin_diverges {
                    load(
                        rt,
                        result_slot.expect("an inline cleanup result owns a temporary"),
                        code,
                    );
                }
                if let Some(parked) = parked {
                    self.release_temporary(parked);
                }
                // Even a diverging copy advances the line mapper to its closing line. The
                // dead jump contributes no bytecode, but the live catch-all must mark its entry.
                self.mark_block_exit(f, code);
            }
            if !fin_diverges {
                if code.is_dead() {
                    code.record_dead_jump_target(after);
                } else {
                    code.goto(after);
                    after_reachable = true;
                }
            }
        } else {
            if let Some(f) = finally {
                self.emit_dead_finalizer_copy(f, code);
            }
            if !fin_diverges {
                code.record_dead_jump_target(after);
            }
        }

        // The `finally` catch-all must protect the body and each catch BODY, but NOT the inlined finally
        // code (normal-path, per-catch, or its own) — otherwise an exception thrown inside an inlined
        // finally re-enters the handler and the finally runs twice. Collect each catch body's range
        // (`[cbody_start, cbody_end)`, ending before that catch's inlined finally).
        for (ordinal, c) in catches.iter().enumerate() {
            let handler = code.new_label();
            // A handler is entered over the exception edge, not by a branch — and a diverging `try`
            // body leaves the stream dead exactly here, so binding must revive on the range it guards
            // rather than on an incoming branch.
            code.bind_handler(handler, &typed_catch_ranges);
            code.set_stack_widths([1]);
            // kotlinc marks the clause's own line, its `catch` keyword's, at the handler's entry: the
            // store of the caught exception belongs to the clause, not to its body's first line.
            if let Some(line) = c.line {
                self.mark_expression_line(expression, line, code);
            }
            let exc_name = krusty::jvm::jvm_class_map::to_jvm_classfile_type_name(c.jvm_class());
            let exc_internal = exc_name.jvm_binary_name();
            let exc_ci = self.cw.class_ref(&exc_internal);
            // Handler entry: the exception is the sole stack value; locals are the pre-`try` state.
            let exc_ty = Ty::obj_name(exc_name);
            // kotlinc's `visitTryWithInfo` enters the catch parameter at the handler, above the
            // result temporary, and leaves it at the end of the catch body, before that catch's
            // copy of the finalizer: every catch, and the catch-all after them, starts from the
            // same frame size.
            let cslot = self.frame.enter(FrameKey::Value(c.var), exc_ty);
            self.slots.insert(c.var, (cslot, exc_ty));
            // The `finally` guards this catch from its ENTRY, the store of the caught exception
            // included — kotlinc protects the handler's own entry the same way it protects the
            // catch-all's, and a throw between the exception edge and the body is still a throw out
            // of the `try` the finalizer belongs to.
            if let Some(finalizer) = finally {
                self.open_finally_segment(finalizer, code);
            }
            if let Some(name) = self
                .ir
                .reified_markers
                .catches
                .get(&expression)
                .and_then(|markers| markers.get(ordinal)?.as_deref())
            {
                // kotlinc's reified catch placeholder, from the plan recorded while the catch
                // type was still the declaration's parameter. The exception stays under the
                // marker's two arguments; the bytecode inliner rewrites this handler's catch
                // type from it.
                code.push_int(7, self.cw);
                code.push_string(name, self.cw);
                let marker = self.cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "reifiedOperationMarker",
                    "(ILjava/lang/String;)V",
                );
                code.invokestatic(marker, 2, 0);
            }
            store(exc_ty, cslot, code);
            if saves_stack {
                code.restore_stack_in_try_catch();
                code.restore_stack(&entry_stack);
            }
            let local_start =
                (code.bytes.len() <= u16::MAX as usize).then_some(code.bytes.len() as u16);
            let cbody_start = code.new_label();
            self.bind(cbody_start, code);
            let cbody_diverges = if is_stmt {
                self.discarding_diverges(c.body)
            } else {
                self.diverges(c.body)
            };
            if let Some(finalizer) = finally {
                self.return_finalizers.push(finalizer);
            }
            let catch_gap_owner = self.return_finalizers.last().copied();
            if let Some(owner) = catch_gap_owner {
                let region_index = self.finally_region(owner);
                let inline_frame = self.active_inline_frame_identity();
                let state = FinallyLocalState::new(&self.return_finalizers);
                self.protected_regions[region_index]
                    .open_catches
                    .push((inline_frame, state));
            }
            if is_stmt || cbody_diverges {
                self.emit_discarded_try_branch(c.body, rt, cbody_diverges, code);
            } else {
                self.emit_try_result(c.body, rt, code);
                store(rt, result_slot.unwrap(), code);
            }
            let catch_state = catch_gap_owner.and_then(|owner| {
                let region_index = self.finally_region(owner);
                self.protected_regions[region_index]
                    .open_catches
                    .pop()
                    .map(|(_, state)| state)
            });
            if finally.is_some() {
                self.return_finalizers.pop();
            }
            self.slots.remove(&c.var);
            self.frame.leave(FrameKey::Value(c.var));
            // The catch body is protected by the finally handler (a throw in a catch runs the finally),
            // but the catch's own inlined finally (below) is not.
            let cbody_end = code.new_label();
            self.bind(cbody_end, code);
            if let Some(finalizer) = finally {
                // As on the normal path: this catch's own inlined copy follows and stays outside.
                self.close_finally_segment(finalizer, code);
            }
            if self.record_locals {
                // The catch parameter is a local like any other: its source spelling and its
                // inline provenance go through the same debug-name boundary, so an expansion's
                // copy is named at the depth it sits at rather than under the bare spelling the
                // source wrote once.
                let rendered = c.binding.as_ref().and_then(|binding| {
                    crate::debug_local_names::catch_parameter(self.ir, binding)
                });
                if let (Some(name), Some(start_pc)) = (rendered.as_deref(), local_start) {
                    let end_pc = code.bytes.len().min(u16::MAX as usize) as u16;
                    let desc = local_variable_desc(exc_ty);
                    let inline_frame = self.active_inline_frame_identity();
                    let raw_len = Some(end_pc.saturating_sub(start_pc));
                    let ranges = match catch_state.as_ref() {
                        Some(state) => state.split(start_pc, raw_len, code.bytes.len()),
                        None => vec![(start_pc, raw_len)],
                    };
                    for (seg_start, seg_len) in ranges {
                        let entry = (seg_start, seg_len, cslot, name.to_string(), desc.clone());
                        if let Some(frame) = inline_frame {
                            code.add_inline_frame_catch(frame, entry);
                        } else {
                            code.add_local_entry(entry.0, entry.1, entry.2, &entry.3, &entry.4);
                        }
                    }
                }
            }
            if !cbody_diverges && !code.is_dead() {
                if let Some(f) = finally {
                    // Same as the normal path: this catch stored the result, and `after` loads it.
                    let parked = result_slot.map(|slot| self.lease_temporary(slot, rt));
                    self.emit_finalizer_copy(f, code);
                    if inline_cleanup_result && !fin_diverges {
                        load(
                            rt,
                            result_slot.expect("an inline cleanup result owns a temporary"),
                            code,
                        );
                    }
                    if let Some(parked) = parked {
                        self.release_temporary(parked);
                    }
                    self.mark_block_exit(f, code);
                }
                if !fin_diverges {
                    // The LAST catch of a `try` with no `finally` is followed immediately by
                    // `after`: nothing stands between them, so the jump would be to the next
                    // instruction. kotlinc falls through there, and the three bytes shift every
                    // offset after them — the exception table's and the line table's alike.
                    // Every other catch has the next handler, or this catch's own copy of the
                    // finalizer, in the way and still needs it.
                    // Falling in leaves the stream live, so `after` is reached without a branch
                    // and its frame is still recorded for the edges that do branch to it.
                    let needs_jump = finally.is_some() || ordinal + 1 != catches.len();
                    if code.is_dead() {
                        if needs_jump {
                            code.record_dead_jump_target(after);
                        }
                    } else {
                        if needs_jump {
                            code.goto(after);
                        }
                        after_reachable = true;
                    }
                }
            } else {
                if let Some(f) = finally {
                    self.emit_dead_finalizer_copy(f, code);
                }
                if !fin_diverges && (finally.is_some() || ordinal + 1 != catches.len()) {
                    code.record_dead_jump_target(after);
                }
            }
            // Preserve catch declaration priority: register every body segment for this catch
            // before moving to the next typed catch.
            for &(range_start, range_end) in &typed_catch_ranges {
                code.add_exception(range_start, range_end, handler, exc_ci);
            }
        }

        // `finally` catch-all: any exception not handled above (in the body or a catch body) runs the
        // `finally` then re-throws. It protects only the body + catch bodies (`fin_ranges`), NOT the
        // inlined finally code — which lies past those ranges, so it doesn't re-catch itself.
        if let Some(f) = finally {
            let mut fin_ranges = self.take_finally_region(f, code);
            let fin_handler = code.new_label();
            // Exception edge — see the `catch` handler above; this one guards the body and every
            // catch body (`fin_ranges`), which are complete by now.
            code.bind_handler(fin_handler, &fin_ranges);
            code.set_stack_widths([1]);
            let thr_ty = Ty::obj("java/lang/Throwable");
            // kotlinc enters the caught throwable as a temporary at the handler, above whatever the
            // `try` still holds (its result temporary), and leaves it after the reload that
            // rethrows it.
            let parked = self.frame.enter_temp(TempRole::CaughtException, thr_ty);
            let tslot = parked.slot();
            // The handler's entry belongs to the finalizer copy it introduces, not to the `finally`
            // keyword — mark it before the store so both copies open on the same line.
            self.mark_finalizer_handler_entry(f, code);
            store(thr_ty, tslot, code);
            if saves_stack && self.transformer_owns_method() {
                // In a method with a coroutine machine the saved operands come back before the
                // finalizer copy as they do in a typed catch; they stay beneath the rethrown
                // exception.
                code.restore_stack_in_try_catch();
                code.restore_stack(&entry_stack);
            }
            // kotlinc protects the handler's own entry — everything ahead of the copy of the
            // finalizer it introduces — with a range of its own.
            let handler_protected_end = code.new_label();
            self.bind(handler_protected_end, code);
            fin_ranges.push((fin_handler, handler_protected_end));
            // The caught exception is LIVE in `tslot` across the whole inlined `finally` (it is
            // re-raised after it), so every StackMapTable frame recorded WHILE emitting the
            // finalizer — a `finally` containing a `try`/`catch` of its own, say — has to type that
            // slot; otherwise the trailing `aload tslot; athrow` reads what the verifier sees as
            // `top`. It is a backend temporary, not a value, and holds its own lease: nested
            // catch-all handlers each lease their own, and a lease cannot collide with a value id.
            let parked = self.lease_frame_temporary(parked, thr_ty);
            self.emit_finalizer_copy(f, code);
            // Re-raise the caught exception after the `finally` — unless the `finally` itself transfers
            // control (`finally { return … }` / `finally { throw … }`), in which case the rethrow is
            // unreachable and emitting it would leave a dead instruction without a stackmap frame.
            if !fin_diverges {
                load(thr_ty, tslot, code);
            }
            self.release_temporary(parked);
            if !fin_diverges {
                code.athrow();
            }
            // `catch_type` 0 = catch-all (any throwable), matching kotlinc's `finally` table entry.
            for (rs, re) in fin_ranges {
                code.add_exception(rs, re, fin_handler, 0);
            }
        }
        if finally.is_some()
            && (inline_cleanup_result || self.ir.inline_copy_provenance(expression).is_some())
        {
            code.sort_exceptions_from(exceptions_before);
        }

        if after_reachable {
            // The result is a backend-owned physical temporary, not a semantic value id. Keep it
            // live from the merge frame at `after` until the load without smuggling a reserved
            // numeric key into the semantic slot map.
            let result_lease = result_slot.map(|slot| self.lease_temporary(slot, rt));
            self.bind(after, code);
            if inline_cleanup_result {
                code.restore_stack_with_result(&entry_stack, slot_words(rt) as u8);
            } else {
                code.restore_stack(&entry_stack);
            }
            if let Some(slot) = result_slot.filter(|_| !inline_cleanup_result && !discarded) {
                // A declaration's initializer line is marked before its saved value is read.
                if self.declared_try == Some(expression) {
                    self.mark_expression_start(expression, code);
                }
                load(rt, slot, code);
            }
            if inline_cleanup_result && discarded {
                discard(rt, code);
            }
            if let Some(lease) = result_lease {
                self.release_temporary(lease);
            }
        } else {
            // Every path diverges — `after` is dead; bind it so any stray reference resolves, but emit
            // no frame (nothing reaches it) and leave no value (the `try` is `Nothing`-typed).
            self.bind(after, code);
            // The call an inlined cleanup belongs to ends under its own line, even where nothing
            // follows it.
            if let Some(&line) = finally.and_then(|f| self.inlined_finalizer_lines.get(&f)) {
                code.mark_line_ending_dead_code(line);
            }
        }
        // kotlinc leaves the result temporary when the `try`'s value is read (or discarded).
        if let Some(temp) = result_temp {
            self.frame.leave_temp(temp);
        }
    }

    /// Leave the loop `label` names, running every `finally` between here and it first.
    ///
    /// Kotlin executes a finalizer when control leaves its `try` by ANY route, not only by `return`.
    /// The finalizers above the loop's entry depth are exactly the ones this transfer leaves; an
    /// outer one belongs to a `try` the loop is nested in and must not run. A finalizer that itself
    /// transfers overrides the pending jump, which is why the emission reports whether it survives.
    ///
    /// kotlinc's `visitBreakContinue` first marks the transfer's line and emits a `nop`, so the
    /// line always has an instruction a debugger can stop on: the finalizer copies or the jump
    /// that follow may start another line at once. The `nop` also closes a protected region the
    /// transfer leaves at an instruction of its own. `RedundantNopsCleanup` keeps it only where
    /// nothing else shares its line, and `NegatedJumps` folds a guard over a same-line transfer
    /// into one inverted jump.
    pub(super) fn emit_loop_transfer(
        &mut self,
        transfer: krusty::ir::ExprId,
        label: &Option<String>,
        brk: bool,
        inline_return: bool,
        code: &mut CodeBuilder,
    ) {
        // A LABELED transfer names the loop the checker bound it to, and only that loop answers.
        // There is deliberately no fallback to the innermost loop: a label no open loop carries
        // means the transfer and its loop disagree about which loop this is, and jumping to the
        // innermost one would emit a program that branches somewhere the source never wrote.
        let open = match self.loop_transfer_target(label) {
            Some(super::non_local_jumps::LoopTransferTarget::Own(open)) => open,
            Some(super::non_local_jumps::LoopTransferTarget::Outer(position)) => {
                self.emit_non_local_loop_jump(transfer, position, brk, code);
                return;
            }
            None => {
                self.run.set_emit_error(format!(
                    "{} names a loop that is not open here: {}",
                    if brk { "break" } else { "continue" },
                    label.as_deref().unwrap_or("<unlabeled>"),
                ));
                return;
            }
        };
        // A `Unit` labeled return (`return@let`, `return@outer`) breaks to the loop exit of the
        // frame the return names. That exit is already `end`. Only the frame's synthetic trailing
        // break falls through its closing brace instead of taking the exit.
        let brace_fallthrough = if brk {
            label
                .as_deref()
                .and_then(|frame| self.unit_return_fallthrough(transfer, frame))
        } else {
            None
        };
        let target = if brk {
            brace_fallthrough.unwrap_or(open.end)
        } else {
            open.cont
        };
        self.write_start_site(transfer, crate::line_numbers::visit_break_continue, code);
        let transfer_line = inline_return.then(|| code.current_line()).flatten();
        let cleanup = self.emit_transfer_finalizers(open.finalizer_depth, code);
        // The synthetic trailing break enters the closing brace that is bound right after it:
        // kotlinc writes no jump there, the lambda's empty tail just falls into its return.
        if cleanup.survives && brace_fallthrough.is_none() {
            self.finish_loop_transfer(
                label,
                target,
                brk,
                transfer_line,
                open.entry_stack_height,
                code,
            );
        }
        cleanup.finish(code);
        self.reopen_finally_segments(code);
    }

    /// Jump to `target` of the loop `label` names, once the `finally` blocks the transfer leaves
    /// have run, with the result an inline-return frame carries on the stack.
    pub(super) fn finish_loop_transfer(
        &mut self,
        label: &Option<String>,
        target: Label,
        brk: bool,
        transfer_line: Option<u16>,
        entry_stack_height: i32,
        code: &mut CodeBuilder,
    ) {
        if !code.is_dead() {
            code.pop_stack_to(entry_stack_height);
        }
        // Every break to an inline-return frame leaves that result on the stack. A path that
        // skips `finally` and a path that never entered it (`setup() ?: return false` beside
        // `return block()`) meet at the same label, and kotlinc's landing use is the store, not
        // another load.
        if brk && !code.is_dead() {
            if let Some(label) = label {
                if let Some((value, ty)) = self.inline_return_result(label) {
                    // A generic return specialized to `Unit` stores `kotlin.Unit.INSTANCE`
                    // and leaves it there. kotlinc does not carry that reference across
                    // `finally`: a later read is its own `getstatic`, and a discarded call
                    // never reloads the slot. A primitive result is carried so every path
                    // into the landing label has it on the stack.
                    let carries = slot_words(ty) > 0
                        && ty != Ty::obj("kotlin/Unit")
                        && !self.discarded_inline_results.contains(&value);
                    if carries {
                        let slot = self.activate_inline_return_frame_result(value, ty, false);
                        load(ty, slot, code);
                        if self
                            .label_stack_resident_values
                            .insert(target, value)
                            .is_some_and(|existing| existing != value)
                        {
                            self.run.set_emit_error(
                                "an inline-return label receives different stack-carried values"
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        }
        // Rewritten returns (`return` / `return@label` lowered to an inline-return frame break)
        // restore their line at the physical jump after finalizers and any result reload,
        // matching kotlinc's `visitReturn`. Ordinary loop `break` / `continue` pass `None`.
        if !code.is_dead() {
            if let Some(line) = transfer_line {
                code.mark_line(u32::from(line));
            }
        }
        code.goto(target);
    }
}

/// The loop-transfer contract's own refusal.
///
/// A `break`/`continue` whose label names no open loop needs malformed IR — the checker binds every
/// labeled transfer to a loop that encloses it — so this builds the IR directly. Before, the lookup
/// fell back to the innermost loop, which turned a disagreement between a transfer and its loop into
/// a jump the source never wrote.
#[cfg(test)]
mod tests {
    use super::split_local_range;
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{IrCatch, IrCatchBinding, IrCatchName, IrConst, IrExpr, IrFile, IrFunction};
    use krusty::jvm::class_node::ClassNode;
    use krusty::types::Ty;

    #[test]
    fn split_local_range_preserves_empty_or_splits_around_gaps() {
        assert_eq!(split_local_range(10, Some(0), 50, &[]), vec![(10, Some(0))]);
        assert_eq!(split_local_range(10, None, 50, &[]), vec![(10, None)]);
        assert_eq!(
            split_local_range(10, Some(30), 50, std::slice::from_ref(&(15..25))),
            vec![(10, Some(5)), (25, Some(15))]
        );
        assert_eq!(
            split_local_range(10, Some(30), 50, &[15..20, 20..25, 28..35]),
            vec![(10, Some(5)), (25, Some(3)), (35, Some(5))]
        );
        assert_eq!(
            split_local_range(10, Some(30), 50, &[10..20, 30..45]),
            vec![(20, Some(10))]
        );
        assert_eq!(
            split_local_range(10, None, 50, std::slice::from_ref(&(20..30))),
            vec![(10, Some(10)), (30, None)]
        );
    }

    #[test]
    fn try_local_and_catch_parameter_split_around_inlined_finally_while_outer_stays_whole() {
        let mut ir = IrFile::default();
        let outer_init = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let outer_var = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(outer_init),
            named: true,
        });
        ir.value_names.insert(outer_var, "outer".into());

        let inner_init = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let inner_var = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::Int,
            init: Some(inner_init),
            named: true,
        });
        ir.value_names.insert(inner_var, "inner".into());
        let inner_read = ir.add_expr(IrExpr::GetValue(1));
        let body_return = ir.add_expr(IrExpr::Return(Some(inner_read)));
        let try_body = ir.add_expr(IrExpr::Block {
            stmts: vec![inner_var, body_return],
            value: None,
        });

        let catch_ret_val = ir.add_expr(IrExpr::Const(IrConst::Int(3)));
        let catch_return = ir.add_expr(IrExpr::Return(Some(catch_ret_val)));
        let catch_body = ir.add_expr(IrExpr::Block {
            stmts: vec![catch_return],
            value: None,
        });
        let catch = IrCatch {
            var: 2,
            binding: Some(IrCatchBinding {
                name: IrCatchName::Source("e".into()),
                provenance: None,
            }),
            ty: Ty::obj("java/lang/RuntimeException"),
            body: catch_body,
            line: None,
        };

        let side_effect = ir.add_expr(IrExpr::Const(IrConst::Int(4)));
        let sink = ir.add_expr(IrExpr::Variable {
            index: 3,
            ty: Ty::Int,
            init: Some(side_effect),
            named: false,
        });
        let finally = ir.add_expr(IrExpr::Block {
            stmts: vec![sink],
            value: None,
        });

        let try_expr = ir.add_expr(IrExpr::Try {
            body: try_body,
            catches: vec![catch],
            finally: Some(finally),
            result: Ty::Unit,
        });
        let fallthrough = ir.add_expr(IrExpr::GetValue(0));
        let fn_body = ir.add_expr(IrExpr::Block {
            stmts: vec![outer_var, try_expr],
            value: Some(fallthrough),
        });
        let fid = ir.add_fun(IrFunction {
            name: "test".into(),
            params: vec![],
            ret: Ty::Int,
            body: Some(fn_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        ir.facts_mut(fid).debug_locals = true;

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "Facade", &run).expect("emit class");
        let parsed = ClassNode::read(&classes[0].1).expect("read class");
        let locals: Vec<(&str, usize)> = parsed
            .methods
            .iter()
            .find(|m| m.name == "test")
            .expect("test")
            .code
            .as_ref()
            .expect("code")
            .local_variables
            .iter()
            .map(|local| (local.name.as_str(), local.slot as usize))
            .collect();
        let count = |name: &str| locals.iter().filter(|&&(n, _)| n == name).count();
        assert_eq!(
            count("outer"),
            1,
            "outer local must not be split: {locals:?}"
        );
        assert_eq!(
            count("inner"),
            2,
            "inner local must split around return finally copy: {locals:?}"
        );
        assert_eq!(
            count("e"),
            2,
            "catch parameter must split around return finally copy: {locals:?}"
        );
    }

    #[test]
    fn a_break_naming_a_loop_that_is_not_open_is_refused_not_redirected() {
        let mut ir = IrFile::default();
        let condition = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let escape = ir.add_expr(IrExpr::Break {
            label: Some("elsewhere".into()),
            inline_return: false,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![escape],
            value: None,
        });
        let loop_expression = ir.add_expr(IrExpr::While {
            cond: condition,
            body,
            update: None,
            post_test: false,
            label: Some("here".into()),
            inline_return_frame: false,
        });
        ir.add_fun(IrFunction {
            name: "box".into(),
            params: vec![],
            ret: Ty::Unit,
            body: Some(loop_expression),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        let run = EmitRun::default();
        assert!(
            emit_for_test(&ir, "Facade", &run).is_none(),
            "a refused transfer must not produce a class file"
        );
        assert_eq!(
            run.emit_error().as_deref(),
            Some("break names a loop that is not open here: elsewhere"),
        );
    }

    #[test]
    fn only_rewritten_inline_return_restores_its_line_after_finally() {
        let lines_for = |inline_return: bool| -> Vec<u16> {
            let mut ir = IrFile::default();
            let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
            let sink = ir.add_expr(IrExpr::Variable {
                index: 0,
                ty: Ty::Int,
                init: Some(zero),
                named: false,
            });
            let jump = ir.add_expr(IrExpr::Break {
                label: Some("L".into()),
                inline_return,
            });
            ir.set_statement_line(jump, 10);
            let try_body = ir.add_expr(IrExpr::Block {
                stmts: vec![jump],
                value: None,
            });
            let fin_val = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
            let fin_set = ir.add_expr(IrExpr::SetValue {
                var: 0,
                value: fin_val,
            });
            ir.set_statement_line(fin_set, 12);
            let finally = ir.add_expr(IrExpr::Block {
                stmts: vec![fin_set],
                value: None,
            });
            let guarded = ir.add_expr(IrExpr::Try {
                body: try_body,
                catches: vec![],
                finally: Some(finally),
                result: Ty::Unit,
            });
            let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
            let loop_body = ir.add_expr(IrExpr::Block {
                stmts: vec![guarded],
                value: None,
            });
            let loop_expr = ir.add_expr(IrExpr::While {
                cond,
                body: loop_body,
                update: None,
                post_test: true,
                label: Some("L".into()),
                inline_return_frame: inline_return,
            });
            let fn_body = ir.add_expr(IrExpr::Block {
                stmts: vec![sink, loop_expr],
                value: None,
            });
            ir.add_fun(IrFunction {
                name: "test".into(),
                params: vec![],
                ret: Ty::Unit,
                body: Some(fn_body),
                is_static: true,
                dispatch_receiver: None,
                param_checks: vec![],
            });
            let run = EmitRun::default();
            let classes = emit_for_test(&ir, "Facade", &run).expect("emit class");
            krusty::jvm::classreader::read_method_code(&classes[0].1, "test", "()V")
                .expect("test code")
                .lines
                .into_iter()
                .map(|(_, line)| line)
                .collect()
        };

        // Source `break` (line 10) marks once before `finally` (line 12); both the exit `goto`
        // and the catch handler's `finally` copy stay on line 12.
        assert_eq!(lines_for(false), vec![10, 12]);
        // Rewritten `return` (line 10) restores line 10 on the `goto` after `finally` (line 12).
        assert_eq!(lines_for(true), vec![10, 12, 10, 12]);
    }
}
