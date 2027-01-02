//! How a spliced lambda's frame ends: its closing brace, and the line its caller resumes on.

use super::super::{CodeBuilder, Emitter};
use super::jump_to_next;
use krusty::ir::{IrDebugLocalProvenance, IrExpr};

impl Emitter<'_> {
    /// Mark a spliced lambda's `}`. A same-file copy keeps the raw line unless a containing frame
    /// maps it. A class regenerated from the inline declaration files the caller as its second
    /// source, so the brace maps with the body; a raw caller line would keep a `nop` the sweep
    /// drops when the brace and the body share a mapped line.
    pub(super) fn mark_spliced_lambda_brace(
        &mut self,
        block: u32,
        line: u32,
        code: &mut CodeBuilder,
    ) {
        if self.regenerated_inline_template().is_some()
            || self
                .ir
                .inline_copy_provenance(block)
                .is_some_and(|frames| frames.len() > 1)
        {
            // The brace is the caller's lambda literal's: it maps as the lambda's body does, under
            // the caller, not under the declaration whose body the frame sits in.
            let lambda_body = match self.ir.expr(block) {
                IrExpr::Block {
                    value: Some(body), ..
                } => *body,
                _ => block,
            };
            self.mark_expression_line(lambda_body, line, code);
        } else {
            code.mark_line(line);
        }
    }

    /// The spliced lambda's closing brace, while its locals are still open.
    pub(super) fn emit_spliced_lambda_brace(&mut self, block: u32, code: &mut CodeBuilder) {
        let Some(line) = self.ir.end_line(block).filter(|line| *line != 0) else {
            return;
        };
        self.mark_spliced_lambda_brace(block, line, code);
        code.nop();
    }

    /// Close the frame of a lambda body spliced into an inline call.
    ///
    /// `brace` is the `{ effects; }` coercion to `Unit`: kotlinc marks the lambda literal's `}`
    /// and emits a `nop` while the lambda locals are still open, then materializes `Unit`. A brace
    /// on its own line starts a new entry; the local-end label on the following `Unit` keeps the
    /// `nop`. A one-line brace shares the body's line and the `nop` goes.
    ///
    /// Otherwise the locals have already ended. The `nop` returns to the inline body's own line
    /// at the invocation the lambda replaced. The local-end label sits on the `nop`, and the next
    /// debug point (the inline-function frame's end, or the consumer) keeps it.
    pub(super) fn close_spliced_lambda_frame(
        &mut self,
        block: u32,
        brace: bool,
        code: &mut CodeBuilder,
    ) {
        self.close_spliced_lambda_frame_with(block, brace, true, false, code);
    }

    /// [`Self::close_spliced_lambda_frame`], where `marks_line` is false when the coercion of the
    /// frame's result already wrote the call's line back (see `restored_call_line`): the closing
    /// mark would repeat that entry. `returned` when [`Self::return_from_spliced_lambda`] already
    /// wrote the lambda's return.
    pub(super) fn close_spliced_lambda_frame_with(
        &mut self,
        block: u32,
        brace: bool,
        marks_line: bool,
        returned: bool,
        code: &mut CodeBuilder,
    ) {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return;
        };
        let opens_frame = stmts.iter().any(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
        });
        if !opens_frame {
            return;
        }
        if code.is_dead() && !returned && !self.ir.returns_past_frame(block) {
            // The lambda left by `return`, `break` or `throw`: kotlinc still writes the line its
            // caller resumes on, in code its dead-code pass removes.
            code.drop_dead_lines();
            let previous = code.set_kept_dead_lines(true);
            self.mark_frame_resumption_line(block, marks_line, code);
            code.set_kept_dead_lines(previous);
            return;
        }
        if code.is_dead() {
            return;
        }
        if brace {
            if let Some(line) = self.ir.end_line(block).filter(|line| *line != 0) {
                // The brace belongs to the lambda supplied by the inner frame's caller. It is a
                // raw source line there, but maps through the containing frame when that caller is
                // itself copied into another inline call.
                self.mark_spliced_lambda_brace(block, line, code);
            } else if let Some(line) = self.ir.source_line(block) {
                code.forget_line();
                self.mark_expression_line(block, line, code);
            }
            // The closing brace is an instruction of its own on the lambda's last line.
            code.nop();
        } else {
            // kotlinc's inliner replaces the lambda's return with `nop; goto end`
            // (`MethodInliner.processReturns`), where the line in effect resumes. The jump ends the
            // coroutine transformer's search for the line after a suspension in the body
            // (`nextDefinitelyHitLineNumber`); the optimizer then removes both.
            if !returned {
                code.nop();
                jump_to_next(code);
            }
            self.mark_frame_resumption_line(block, marks_line, code);
            if self.binds_inlined_suspend_lambda(stmts) {
                self.mark_after_inlined_suspend_lambda(block, code);
            }
            // An external declaration whose body is this call returns its result right away: the
            // inliner replaces that return the same way, keeping the `nop` on the resumed line.
            if self.ir.external_inline_expansions.contains(&block)
                && !self.ir.external_frame_closes.contains_key(&block)
            {
                code.nop();
                jump_to_next(code);
            }
            // A `nop` stays on the resumed line of a method the transformer does not take: after
            // a `Unit` lambda kotlinc's `getstatic Unit.INSTANCE; pop` leaves one where its
            // pop-backward step removes the pair, and this frame never materializes that result.
            // Where only local returns reach the join, that `nop` is the one kotlinc's inliner
            // writes for the lambda's final return: it has the resumed line to itself.
            let joined_by_jumps =
                std::mem::take(&mut self.operand_lines.frame_joined_only_by_jumps);
            if !self.transformer_owns_method() || joined_by_jumps {
                code.nop();
            }
        }
    }

    /// The spliced body ran under its own lines: kotlinc resets the line in effect after an
    /// inlined body, so the frame's closing mark is written even when it names that line.
    pub(super) fn mark_frame_resumption_line(
        &mut self,
        block: u32,
        marks_line: bool,
        code: &mut CodeBuilder,
    ) {
        if let Some(line) = self.ir.source_line(block).filter(|_| marks_line) {
            code.forget_line();
            self.mark_expression_line(block, line, code);
        }
    }
}
