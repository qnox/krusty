//! How an external inline expansion's body opens: kotlinc's `nop` on the call's line, after the
//! call's operands and before the body's first frame marker, and which operand store carries the
//! call's line.

use super::super::{CodeBuilder, Emitter};
use krusty::ir::{IrDebugLocalProvenance, IrExpr};

/// The position of an external inline expansion's first frame marker, after the bindings of the
/// call's operands, and the call line its opening `nop` carries.
#[derive(Clone, Copy)]
pub(super) struct InlineBodyOpening {
    block: u32,
    pub(super) marker_index: usize,
    /// The expansion opens its own function frame, so the statements before it bind the inline
    /// callable's parameters.
    binds_operands: bool,
    pub(super) receiver_anchor: Option<usize>,
    pub(super) line: Option<u32>,
}

impl Emitter<'_> {
    /// kotlinc's `InlineCodegen` starts every inlined body with a `nop` on the call's line, after
    /// the call's operands and before the body's first frame marker. The redundant-`nop` sweep
    /// keeps it only when that line has no other instruction: `run { 1 }` keeps it, while
    /// `value.let { ... }` loses it to the receiver load already on that line.
    pub(super) fn external_inline_body_opening(
        &self,
        block: u32,
        stmts: &[u32],
    ) -> Option<InlineBodyOpening> {
        if !self.ir.external_inline_expansions.contains(&block) {
            return None;
        }
        let line = self.ir.source_line(block).filter(|line| *line != 0);
        let marker_index = stmts.iter().position(|&statement| {
            matches!(
                self.ir.debug_local_provenance(statement),
                Some(
                    IrDebugLocalProvenance::FunctionFrameMarker { .. }
                        | IrDebugLocalProvenance::AccessorFrameMarker { .. }
                        | IrDebugLocalProvenance::LambdaFrameMarker { .. }
                )
            )
        });
        // A body with no frame marker of its own (a function value invoked directly) still opens
        // where the call's operand stores end.
        let marker_index = marker_index.or_else(|| {
            let bound = stmts
                .iter()
                .take_while(|&&statement| self.ir.call_operand_bindings.contains(&statement))
                .count();
            (bound > 0 && bound < stmts.len()).then_some(bound)
        })?;
        let marker = self.ir.debug_local_provenance(stmts[marker_index]);
        let binds_operands = !matches!(
            marker,
            Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
        );
        let receiver_anchor = marker_index.checked_sub(1).filter(|&index| {
            let Some(IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. }) = marker
            else {
                return false;
            };
            let receiver = stmts[index];
            self.ir.debug_local_provenance(receiver)
                == Some(IrDebugLocalProvenance::InlineLambdaReceiver { implementation })
                && matches!(
                    self.ir.expr(receiver),
                    IrExpr::Variable { init: Some(init), .. }
                        if matches!(self.ir.expr(*init), IrExpr::GetValue(_))
                )
        });
        Some(InlineBodyOpening {
            block,
            marker_index,
            binds_operands,
            receiver_anchor,
            line,
        })
    }

    /// Whether the statement after `index` of `block` is the inlined lambda's parameter, bound
    /// straight from the variable the statement at `index` declares.
    fn lambda_parameter_takes_next(&self, block: u32, index: usize) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return false;
        };
        let Some(&next) = stmts.get(index + 1) else {
            return false;
        };
        matches!(
            self.ir.debug_local_provenance(next),
            Some(IrDebugLocalProvenance::InlineLambdaParameter { .. })
        ) && self.reads_variable_of_block(block, next)
    }

    /// Whether the variable `declaration` is bound straight from a local's read.
    fn binds_local_read(&self, declaration: u32) -> bool {
        matches!(
            self.ir.expr(declaration),
            IrExpr::Variable { init: Some(init), .. } if self.plain_local_operand(*init)
        )
    }

    /// Whether the variable `declaration` is bound straight from a read of an earlier variable of
    /// `block` itself (the call's receiver operand): the read is the first instruction of its
    /// store, where the call's line starts. A local read from outside the block keeps the lines
    /// its own emission writes.
    fn reads_variable_of_block(&self, block: u32, declaration: u32) -> bool {
        let IrExpr::Block { stmts, .. } = self.ir.expr(block) else {
            return false;
        };
        let IrExpr::Variable {
            init: Some(init), ..
        } = self.ir.expr(declaration)
        else {
            return false;
        };
        let IrExpr::GetValue(read) = self.ir.expr(*init) else {
            return false;
        };
        stmts.iter().take_while(|&&statement| statement != declaration).any(|&statement| {
            matches!(self.ir.expr(statement), IrExpr::Variable { index, .. } if index == read)
        })
    }

    /// The inline callable's parameters bound before an external expansion's first frame marker hold
    /// the call's operands. kotlinc's `genValueAndPut` stores each straight into its parameter
    /// slot, with no line of its own, as a same-module call's operands are bound
    /// ([`Self::enter_copied_function_frame`]). A spliced lambda's own parameter is stored inside
    /// the body, after the opening, and keeps the call's line.
    pub(super) fn open_external_inline_body(
        &mut self,
        opening: Option<InlineBodyOpening>,
        index: usize,
        statement: u32,
        code: &mut CodeBuilder,
    ) {
        let Some(opening) = opening else {
            return;
        };
        if index < opening.marker_index {
            if opening.binds_operands {
                self.copied_operand_binding = Some(statement);
            } else if matches!(
                self.ir.debug_local_provenance(statement),
                Some(IrDebugLocalProvenance::InlineLambdaParameter { .. })
            ) && !code.is_dead()
            {
                // The lambda's parameter takes the call's operand ahead of the frame marker, and
                // the call's line starts at that store, after the operand's own lines.
                if let Some(line) = opening.line {
                    if self.reads_variable_of_block(opening.block, statement) {
                        self.mark_expression_line(opening.block, line, code);
                        self.operand_lines.receiver_line_written = Some(statement);
                        // The inliner opens the body with its `nop` once the operand is stored,
                        // and the parameter takes the operand inside it. The `nop` stays where
                        // the operand's own store left a debug point ahead of it.
                        code.nop();
                        code.mark_unnamed_label();
                        self.operand_lines.opening_nop_written = Some(opening.block);
                    } else if !self.binds_local_read(statement) {
                        self.operand_lines.value_class_receiver_line =
                            Some((statement, opening.block, line));
                    }
                }
            } else if self.ir.debug_local_provenance(statement).is_none()
                && self.ir.call_operand_bindings.contains(&statement)
                && (!self.binds_local_read(statement)
                    || self.lambda_parameter_takes_next(opening.block, index))
            {
                // The call's receiver is evaluated first and stored into its parameter slot with
                // no line of its own, a plain local's read included.
                self.copied_operand_binding = Some(statement);
            } else if opening.receiver_anchor == Some(index) && !code.is_dead() {
                // In a direct lambda expansion, the receiver load starts the call's line.
                // A value class local is stored into the receiver through the box coercion the
                // inliner erases, so the line starts at that store.
                if let Some(line) = opening.line {
                    if self.receiver_stores_value_class_local(statement) {
                        self.operand_lines.value_class_receiver_line =
                            Some((statement, opening.block, line));
                    } else {
                        self.mark_expression_line(opening.block, line, code);
                    }
                }
            }
            return;
        }
        if index != opening.marker_index || code.is_dead() {
            return;
        }
        if self.operand_lines.opening_nop_written.take() == Some(opening.block) {
            return;
        }
        if let Some(line) = opening.line {
            self.mark_expression_line(opening.block, line, code);
            code.nop();
            // The inlined body's first label follows the inliner's leading `nop`.
            code.mark_unnamed_label();
        }
    }
}
