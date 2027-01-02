//! The return of a copied inline function's frame, and the suspension whose erased result that
//! return carries.

use super::jump_to_next;
use crate::ir_emit::{CodeBuilder, Emitter};
use krusty::ir::IrExpr;

impl Emitter<'_> {
    /// The block, reached from `value` through empty carrier blocks, that ends in a
    /// `suspendCoroutineUninterceptedOrReturn` block whose result its value coerces to `Unit`.
    /// kotlinc's inlined function returns that result: the frame's return comes before the pop
    /// of it, which the discarding caller emits.
    pub(in crate::ir_emit::block_scope) fn suspension_returned_as_unit(
        &self,
        mut value: u32,
    ) -> Option<u32> {
        loop {
            let IrExpr::Block {
                stmts,
                value: Some(inner),
            } = self.ir.expr(value)
            else {
                return None;
            };
            if let Some(&last) = stmts.last() {
                return (self.is_unit_value(*inner) && self.ir.is_unintercepted_suspension(last))
                    .then_some(value);
            }
            value = *inner;
        }
    }

    /// Whether `value` is `Unit.INSTANCE`, through blocks without statements.
    fn is_unit_value(&self, mut value: u32) -> bool {
        while let IrExpr::Block {
            stmts,
            value: Some(inner),
        } = self.ir.expr(value)
        {
            if !stmts.is_empty() {
                return false;
            }
            value = *inner;
        }
        matches!(self.ir.expr(value), IrExpr::UnitInstance)
    }

    /// kotlinc's inliner replaces a copied callee's return with `nop; goto end`
    /// (`MethodInliner.processReturns`). The return keeps its line, the returned expression's
    /// last, so a multi-line body ends on that line. The jump ends the coroutine transformer's
    /// search for the line after a suspension point (`nextDefinitelyHitLineNumber`); the optimizer
    /// then removes it.
    pub(in crate::ir_emit::block_scope) fn return_from_copied_function(
        &mut self,
        value: Option<u32>,
        code: &mut CodeBuilder,
    ) {
        // A body whose every path returns inside has no return at its end: kotlinc's inliner
        // writes the `nop; goto` at those returns, so nothing follows the last path's end.
        let returns_only = self
            .inline_returns
            .take_frame_exit_reached_by_returns_only();
        if code.is_dead() || returns_only {
            return;
        }
        // A nested copied call returns its own value: this frame's return is that call's. An
        // inlined lambda's invocation is a call of the callee's own, whose line its frame's close
        // already restored, so the return stays on it.
        let mut returned = value;
        // A `suspendCoroutineUninterceptedOrReturn` block is an inline call of its own, which
        // ends on its own last line.
        while let Some(IrExpr::Block {
            stmts,
            value: Some(inner),
        }) = returned
            .filter(|&expression| {
                !self.closes_copied_function_frame(expression)
                    && !self.ir.is_unintercepted_suspension(expression)
            })
            .map(|expression| self.ir.expr(expression))
        {
            if self.opens_spliced_lambda_frame(stmts) {
                returned = None;
                break;
            }
            // A checked coercion to `Unit` ends where the expression it coerces ends: that
            // expression is what kotlinc's inlined function returns.
            if matches!(self.ir.expr(*inner), IrExpr::UnitInstance) {
                if let Some(&coerced) = stmts.last() {
                    returned = Some(coerced);
                    break;
                }
            }
            returned = Some(*inner);
        }
        if let Some((returned, line)) = returned.and_then(|returned| {
            self.ir
                .end_line(returned)
                .or_else(|| self.ir.source_line(returned))
                .filter(|line| *line != 0)
                .map(|line| (returned, line))
        }) {
            self.mark_expression_line(returned, line, code);
        }
        code.nop();
        jump_to_next(code);
    }
}
