//! The outermost scope of an inline lambda's own method.
//!
//! kotlinc compiles an inline lambda to a method whose body block is the method's outermost scope:
//! its locals close at the method's end, while a nested block's locals close where that block ends.
//! A destructured parameter keeps its component rows with the parameters. A lambda that returns
//! locally is prepared as an inline-return frame around its body, so the body's block closes where
//! the returns join. Its locals still belong to the outermost scope and are held here until the
//! lambda's table is recorded.

use super::block_scope::OpenLocal;
use super::{CodeBuilder, Emitter};
use krusty::ir::{ExprId, IrExpr, IrFile};

/// The body block of the inline lambda whose method is being compiled, and the locals it closed.
#[derive(Default)]
pub(super) struct LambdaBodyScope {
    /// A scratch lambda method is being emitted, including templates without local returns.
    active: bool,
    /// The body's block, once the lambda's template is known to wrap it in a frame.
    root: Option<ExprId>,
    /// The block depth the body's block opened at.
    depth: Option<usize>,
    /// The safe-call guard at the end of a lambda whose result is coerced to Unit.
    unit_safe_call_tail: Option<ExprId>,
    /// The body's own locals, closed with their ranges ended, in declaration order.
    closed: Vec<OpenLocal>,
}

impl LambdaBodyScope {
    /// The scope of a lambda whose template is `template`: the body a local return frame wraps.
    pub(super) fn of_template(ir: &IrFile, template: ExprId) -> Self {
        let root = ir.inline_return_frame_body(template);
        Self {
            active: true,
            root,
            depth: None,
            unit_safe_call_tail: unit_safe_call_tail(ir, root.unwrap_or(template)),
            closed: Vec::new(),
        }
    }

    pub(super) fn discards_unit_at(&self, guard: ExprId) -> bool {
        self.unit_safe_call_tail == Some(guard)
    }

    /// The locals whose ranges closed before the lambda's table was recorded.
    pub(super) fn into_closed(self) -> Vec<OpenLocal> {
        self.closed
    }
}

fn unit_safe_call_tail(ir: &IrFile, body: ExprId) -> Option<ExprId> {
    let IrExpr::Block {
        stmts,
        value: Some(unit),
    } = ir.expr(body)
    else {
        return None;
    };
    if !matches!(ir.expr(*unit), IrExpr::UnitInstance) {
        return None;
    }
    let effect = *stmts.last()?;
    if !ir.safe_calls.contains(&effect) {
        return None;
    }
    let IrExpr::Block { value, .. } = ir.expr(effect) else {
        return None;
    };
    *value
}

impl Emitter<'_> {
    /// Note that `block` opened at the current depth, when it is the lambda body's block.
    pub(super) fn note_lambda_body_block(&mut self, block: ExprId) {
        let scope = &mut self.lambda_body_scope;
        if scope.root == Some(block) && scope.depth.is_none() {
            scope.depth = Some(self.block_depth);
        }
    }

    /// Hold a lambda body local or destructured parameter component with its original range end.
    /// Return the local to the caller for immediate recording when it belongs to another scope.
    pub(super) fn hold_lambda_body_local(
        &mut self,
        depth: usize,
        mut local: OpenLocal,
        end: u16,
    ) -> Option<OpenLocal> {
        let scope = &mut self.lambda_body_scope;
        let parameter_component =
            scope.active && local.destructured_parameter_component && local.inline_frame.is_none();
        let body_local = scope.depth == Some(depth) && local.depth == depth;
        if !body_local && !parameter_component {
            return Some(local);
        }
        local.explicit_end.get_or_insert(end);
        scope.closed.push(local);
        None
    }
}

/// Record the lambda body's held `locals` through the method's end `end` unless
/// they ended earlier.
pub(super) fn record_body_locals(locals: Vec<OpenLocal>, end: u16, code: &mut CodeBuilder) {
    for local in locals {
        let length = local
            .explicit_end
            .unwrap_or(end)
            .saturating_sub(local.start);
        local.record(Some(length), code);
    }
}
