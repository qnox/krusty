//! The frame a default lambda's splice opens: its captures stored in locals of their own before
//! the frame, its value parameters stored again inside it, as kotlinc's `$default` stub and the
//! lambda's class do.

use super::{inline_callee, BodyLowering};
use crate::ir::{ExprId, IrDebugLocalProvenance, IrExpr, IrInlineLocalRole};
use crate::types::Ty;

impl BodyLowering<'_> {
    /// Store each value `lambda` captures in a local of its own, and make the lambda capture those
    /// locals. Answers the declarations.
    pub(super) fn store_default_lambda_captures(
        &mut self,
        lambda: ExprId,
        default: ExprId,
        function: crate::ir::FunId,
        frame: &inline_callee::InlineFrame,
    ) -> Option<Vec<ExprId>> {
        let IrExpr::Lambda {
            impl_fn, captures, ..
        } = self.ir.expr(lambda).clone()
        else {
            return None;
        };
        let types = self.ir.functions.get(impl_fn as usize)?.params.clone();
        let mut stored = Vec::new();
        let mut captured = Vec::with_capacity(captures.len());
        for (capture, ty) in captures.into_iter().zip(types) {
            if !matches!(self.ir.expr(capture), IrExpr::GetValue(_)) {
                captured.push(capture);
                continue;
            }
            let slot = self.allocate_temporary();
            let declaration = self.ir.add_expr(IrExpr::Variable {
                index: slot,
                ty,
                init: Some(capture),
                named: false,
            });
            // The stub's code, written where the default is: its line maps through the callee.
            if let Some(line) = self.ir.source_line(default).filter(|line| *line != 0) {
                self.ir.set_source_line(declaration, line);
                self.ir.set_statement_line(declaration, line);
            }
            frame.record_copy(self.ir, declaration, function);
            self.ir.set_debug_local_provenance(
                declaration,
                IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DefaultedValue, 1),
            );
            frame.record_copy(self.ir, capture, function);
            if let Some(line) = self.ir.source_line(default).filter(|line| *line != 0) {
                self.ir.set_source_line(capture, line);
            }
            stored.push(declaration);
            captured.push(self.ir.add_expr(IrExpr::GetValue(slot)));
        }
        let IrExpr::Lambda { captures, .. } = &mut self.ir.exprs[lambda as usize] else {
            return None;
        };
        *captures = captured;
        Some(stored)
    }

    /// The declarations that store each value parameter of a default lambda again inside its
    /// frame, each `(operand slot, frame slot, type, source name)`. The body reads the frame's own
    /// declaration; the JVM gives it the operand's slot, as kotlinc does.
    pub(super) fn default_lambda_frame_parameters(
        &mut self,
        parameters: Vec<(u32, u32, Ty, String)>,
    ) -> Vec<ExprId> {
        let mut declarations = Vec::with_capacity(parameters.len());
        for (slot, frame, ty, name) in parameters {
            let value = self.ir.add_expr(IrExpr::GetValue(slot));
            self.ir.set_logical_type(value, ty);
            let declaration = self.ir.add_expr(IrExpr::Variable {
                index: frame,
                ty,
                init: Some(value),
                named: true,
            });
            self.ir.value_names.insert(declaration, name);
            self.ir.set_debug_local_provenance(
                declaration,
                IrDebugLocalProvenance::DefaultLambdaParameter { depth: 0 },
            );
            declarations.push(declaration);
        }
        declarations
    }
}
