//! Invocations of a function value that an inlined lambda captured (`InvokeFunction`'s
//! `captured_callee`).

use super::{for_each_child, ExprId, IrExpr, IrFile};

impl IrFile {
    /// Drop the mark from the invocations `body` writes itself, for a lambda that is realized as a
    /// method of its own and so is never inlined. Those of a lambda expanded in it keep theirs:
    /// that lambda captured the value.
    pub fn unmark_captured_invocations(&mut self, body: ExprId) {
        let mut pending = vec![body];
        while let Some(expression) = pending.pop() {
            if let IrExpr::Block { stmts, .. } = self.expr(expression) {
                if stmts
                    .iter()
                    .any(|&statement| matches!(self.expr(statement), IrExpr::InlineFrameMarker))
                {
                    continue;
                }
            }
            if let IrExpr::InvokeFunction {
                captured_callee, ..
            } = &mut self.exprs[expression as usize]
            {
                *captured_callee = false;
            }
            for_each_child(&self.exprs, expression, &mut |child| pending.push(child));
        }
    }
}
