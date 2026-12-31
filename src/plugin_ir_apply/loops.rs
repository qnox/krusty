//! Decodes loops and the jumps out of them.

use krusty_plugin_api::ir::{LoopBodyIr, LoopIr};

use super::BodyDecoder;
use crate::ir::{ExprId, IrExpr};
use crate::types::Ty;

/// The loops of one declaration's body, which its lambdas are part of.
#[derive(Default)]
pub(super) struct DecodedLoops {
    /// The labels of the loops the decoder is inside, outermost first.
    open: Vec<String>,
    /// How many loops have been labelled.
    pub(super) labelled: u32,
}

impl DecodedLoops {
    /// What a lambda's body starts with: inside no loop, and numbering on.
    pub(super) fn in_lambda(&self) -> Self {
        Self {
            open: Vec::new(),
            labelled: self.labelled,
        }
    }
}

impl BodyDecoder<'_, '_> {
    pub(super) fn loop_expr(&mut self, loop_ir: &LoopIr) -> Result<(ExprId, Ty), String> {
        // A `do`-`while`'s condition sees what its body declares.
        let saved = self.values.len();
        let parts = self.loop_parts(loop_ir);
        self.values.truncate(saved);
        let (cond, body, label) = parts?;
        let expr = self.ir.add_expr(IrExpr::While {
            cond,
            body,
            update: None,
            post_test: loop_ir.post_test,
            label: Some(label),
            inline_return_frame: false,
        });
        self.ir.set_logical_type(expr, Ty::Unit);
        Ok((expr, Ty::Unit))
    }

    fn loop_parts(&mut self, loop_ir: &LoopIr) -> Result<(ExprId, ExprId, String), String> {
        // No two loops a jump could confuse may share a label, in this body or one it is
        // inlined into.
        let label = format!("$plugin_loop_{}_{}", self.owner.raw(), self.loops.labelled);
        self.loops.labelled += 1;
        let leading = (!loop_ir.post_test)
            .then(|| self.loop_condition(loop_ir))
            .transpose()?;
        self.loops.open.push(label.clone());
        let body = self.loop_body(&loop_ir.body);
        self.loops.open.pop();
        let body = body?;
        let cond = match leading {
            Some(cond) => cond,
            None => self.loop_condition(loop_ir)?,
        };
        Ok((cond, body, label))
    }

    fn loop_condition(&mut self, loop_ir: &LoopIr) -> Result<ExprId, String> {
        let (cond, ty) = self.expression(&loop_ir.condition)?;
        self.require_assignable(ty, Ty::Boolean, "loop condition")?;
        Ok(cond)
    }

    fn loop_body(&mut self, body: &LoopBodyIr) -> Result<ExprId, String> {
        let stmts = match body {
            LoopBodyIr::Expression(body) => return Ok(self.expression(body)?.0),
            LoopBodyIr::Empty => Vec::new(),
            LoopBodyIr::Braced { statements, .. } => statements
                .iter()
                .map(|statement| self.statement(statement))
                .collect::<Result<_, _>>()?,
        };
        let block = self.ir.add_expr(IrExpr::Block { stmts, value: None });
        self.ir.set_logical_type(block, Ty::Unit);
        Ok(block)
    }

    pub(super) fn jump(&mut self, depth: u32, next: bool) -> Result<(ExprId, Ty), String> {
        let label = self
            .loops
            .open
            .iter()
            .rev()
            .nth(depth as usize)
            .cloned()
            .ok_or_else(|| "plugin IR jumps out of a loop that is not there".to_string())?;
        let expr = self.ir.add_expr(if next {
            IrExpr::Continue { label: Some(label) }
        } else {
            IrExpr::Break {
                label: Some(label),
                inline_return: false,
            }
        });
        self.ir.set_logical_type(expr, Ty::Nothing);
        Ok((expr, Ty::Nothing))
    }
}
