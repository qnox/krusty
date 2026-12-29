//! JVM emission of a common-IR loop (kotlinc's `visitWhileLoop` and `visitDoWhileLoop`).

use krusty::ir::{ExprId, IrExpr};

use super::{debug_lines, CodeBuilder, Emitter};

impl Emitter<'_> {
    /// Emit an `IrExpr::While`: a pre-test loop, a `do…while`, or either with an update run at the
    /// `continue` target.
    ///
    /// Lowering generates a `for` loop's control — its update, its exit test, the bottom condition of
    /// its `do…while` shape — out of the loop itself, as kotlinc's `ForLoopsLowering` builds them at
    /// the loop's offsets, so that control carries the loop's source line. A `for` is always a
    /// statement, so its line is the statement line in effect where the loop begins.
    pub(super) fn emit_while(&mut self, expression: ExprId, code: &mut CodeBuilder) {
        let IrExpr::While {
            cond,
            body,
            update,
            post_test,
            label,
            inline_return_frame,
        } = self.ir.expr(expression).clone()
        else {
            unreachable!("emit_while is called on a loop");
        };
        let loop_line = self
            .ir
            .source_line(expression)
            .filter(|&line| line != 0)
            .or(self.statement_line)
            .filter(|_| !self.ir.is_positionless(expression));
        let start = code.new_label();
        let cont = code.new_label();
        let end = code.new_label();
        let spills_operands = !inline_return_frame
            && !self.ir.inline_return_frames.contains_key(&expression)
            && code.stack_height() != 0;
        let saved_stack = code.stack_height();
        if spills_operands {
            code.inline_call_marker(true);
            code.save_inline_stack_prefix();
        }
        let entry_stack_height = code.stack_height();
        self.bind(start, code);
        // A pre-test loop checks the condition before the body; a `do…while` skips this and
        // tests at the bottom (`cont`), so the body always runs once.
        if !post_test && self.emit_cond_branch(cond, end, false, code) {
            // `while (false)`: the jump-out is unconditional, so the body/update/back-edge
            // that would follow are unreachable — emitting them leaves frameless dead code
            // the verifier rejects. kotlinc emits no body for a never-entered loop either.
            self.bind(end, code);
            if spills_operands {
                code.inline_call_marker(false);
                code.restore_inline_stack_prefix(saved_stack);
            }
            return;
        }
        // `continue` targets `cont` (run the update / bottom test); `break` targets `end`.
        //
        // A PRE-TEST loop with no update has nothing at the bottom but the back edge, so
        // `cont` would be a jump to a jump: `continue` reaches the condition either way, and
        // kotlinc branches to it directly. Using the condition itself as the continue target
        // removes the hop, and leaves the back edge below reachable only by falling out of
        // the body — where a body that always jumps makes it dead, which is what kotlinc
        // emits for a loop whose every path continues or breaks.
        let bottom = if post_test || update.is_some() {
            cont
        } else {
            start
        };
        self.loop_stack.push(super::non_local_jumps::OpenLoop {
            cont: bottom,
            end,
            label: label.clone(),
            finalizer_depth: self.return_finalizers.len(),
            entry_stack_height,
        });
        let trailing_unit_return = self.trailing_unit_return_break(body, label.as_deref());
        // A `Unit` frame's labeled return keeps this loop exit. The exit is bound after the
        // lambda's closing brace, and only the synthetic trailing break falls into the brace.
        let brace_fallthrough = label.as_deref().and_then(|frame| {
            self.defer_unit_frame_loop_end(frame, end)
                .then(|| code.new_label())
        });
        if let (Some(frame), Some(trailing)) = (label.clone(), trailing_unit_return) {
            self.enter_unit_return_frame(frame, trailing, brace_fallthrough);
        }
        let enclosing_terminal_target = self.terminal_statement_target.replace(bottom);
        // A lowered `for` loop's body is a transparent scope (kotlinc's `IrComposite`): what it
        // declares itself stays in scope until the loop ends.
        let transparent_body = !post_test && self.ir.transparent_loop_bodies.contains(&expression);
        let mut retained_body_scope = if post_test || transparent_body {
            match self.ir.expr(body).clone() {
                // Kotlin's `do` body and bottom condition share one lexical scope. Keep the
                // body's exact local-slot map alive until after the condition; closing the
                // ordinary block here would make a legal `do { val x = ... } while (x ...)`
                // read an undeclared value. `post_test` is the checked common-IR fact that
                // authorizes this lifetime, so no source-shape lookup is involved.
                IrExpr::Block { stmts, value } => {
                    let saved = self.open_slot_scope(code);
                    let emitted = self.emit_open_block(
                        super::block_scope::OpenBlock {
                            block: body,
                            stmts,
                            value,
                            materialize_tail: false,
                        },
                        Some(bottom),
                        super::block_scope::InlineBodyEntry::default(),
                        false,
                        code,
                    );
                    debug_assert!(emitted.reserved_inline_stack.is_none());
                    if emitted.retains_postfix_temporary {
                        code.nop();
                    }
                    if let Some(discarded) = emitted.discard_after_close {
                        super::discard(self.value_ty(discarded), code);
                    }
                    Some(saved)
                }
                _ => {
                    self.emit(body, code);
                    None
                }
            }
        } else {
            self.emit(body, code);
            None
        };
        self.terminal_statement_target = enclosing_terminal_target;
        if trailing_unit_return.is_some() {
            self.leave_unit_return_frame();
        }
        // A pre-test body's block has restored its slot map. A post-test body's block stays
        // open here because `continue` and the condition are inside that same Kotlin scope.
        if bottom == cont {
            self.bind(cont, code);
        }
        if post_test
            && retained_body_scope.is_some()
            && !self.ir.for_loop_next_loops.contains(&expression)
        {
            self.end_unreferenced_do_while_locals([update, Some(cond)], code);
        }
        // The update is part of the loop, so it keeps the `break`/`continue` scope active — the
        // non-overflowing counted loop puts its `if (i == end) break` here (before the increment)
        // so a `continue` lands on it too, instead of skipping straight to the wrapping `i++`.
        if let Some(u) = update {
            if self.ir.source_line(u).is_none() {
                debug_lines::mark_loop_control(loop_line, code);
            }
            self.emit(u, code);
        }
        if post_test {
            // `do…while`: loop back while the condition holds, then fall through to `end`.
            // A `while (true)` back-edge IS unconditional, and the only thing after it is the
            // `frame(end)`/`bind(end)` below — which is exactly what a dead-but-framed `end`
            // needs, so the flag is deliberately ignored here. Anything emitted after this
            // point in future would have to honour it.
            //
            // The condition is inside this loop: `do { … } while (break)` leaves THIS loop.
            // Popping the loop first would make that transfer miss the loop it names.
            if self.ir.source_line(cond).is_none() {
                debug_lines::mark_loop_control(loop_line, code);
            }
            let _ = self.emit_cond_branch(cond, start, true, code);
            if let Some(saved) = retained_body_scope.take() {
                self.close_scope_locals(code, false);
                self.block_depth -= 1;
                self.restore_slot_scope(saved, code);
            }
        } else if !(trailing_unit_return.is_some() && brace_fallthrough.is_some()) {
            // The synthetic trailing break of a `Unit` frame writes no jump into the brace, so the
            // body's end flows into it and there is no back edge.
            code.goto(start);
        }
        self.loop_stack.pop();
        if label
            .as_deref()
            .is_some_and(|frame| self.has_inline_return_result(frame))
        {
            self.inline_returns.note_frame_exit(code.is_dead());
        }
        if let Some(fallthrough) = brace_fallthrough {
            self.bind(fallthrough, code);
        } else {
            self.bind(end, code);
        }
        code.mark_marker_end();
        if let Some(saved) = retained_body_scope {
            self.close_scope_locals(code, false);
            self.block_depth -= 1;
            self.restore_slot_scope(saved, code);
        }
        if spills_operands {
            code.inline_call_marker(false);
            code.restore_inline_stack_prefix(saved_stack);
        }
    }

    /// The synthetic `break` a `Unit` inline-return frame appends so the closing brace stays
    /// reachable from the path that does not return.
    fn trailing_unit_return_break(&self, body: ExprId, label: Option<&str>) -> Option<ExprId> {
        let label = label?;
        if self.has_inline_return_result(label)
            || !self
                .ir
                .inline_return_frames
                .values()
                .any(|frame| frame == label)
        {
            return None;
        }
        let IrExpr::Block { stmts, value: None } = self.ir.expr(body) else {
            return None;
        };
        let last = *stmts.last()?;
        match self.ir.expr(last) {
            IrExpr::Break {
                label: Some(found), ..
            } if found == label => Some(last),
            _ => None,
        }
    }

    /// `endUnreferencedDoWhileLocals`: any open local at or below this loop's block depth (including
    /// locals inside a transparent callable-scope block such as a `tailrec` body, matching
    /// `close_scope_locals`) may be undeclared when a `continue` reaches the condition, so unless
    /// the condition reads it, its range ends where the condition starts. The update is part of
    /// kotlinc's condition.
    fn end_unreferenced_do_while_locals(
        &mut self,
        condition: [Option<ExprId>; 2],
        code: &mut CodeBuilder,
    ) {
        let mut read = krusty::fx_hash::HashSet::default();
        let mut pending: Vec<ExprId> = condition.into_iter().flatten().collect();
        while let Some(expression) = pending.pop() {
            if let IrExpr::GetValue(value) = self.ir.expr(expression) {
                if let Some(&(slot, _)) = self.slots.get(value) {
                    read.insert(slot);
                }
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        let end = code.bytes.len().min(u16::MAX as usize) as u16;
        let depth = self.block_depth;
        for local in &mut self.open_locals {
            if local.depth >= depth && !read.contains(&local.slot) {
                local.explicit_end.get_or_insert(end);
            }
        }
    }
}
