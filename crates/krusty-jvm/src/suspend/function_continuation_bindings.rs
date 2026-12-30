//! The continuation parameter an inlined suspend function binds, and the suspension points that
//! pass it on.
//!
//! Common lowering binds a spliced suspend function's `$completion` beside its other operands. A
//! suspension point of that function's body takes it as its continuation operand, where kotlinc's
//! inliner leaves the callee's own parameter; a suspension point outside every such frame takes
//! the function's own continuation.

use krusty::ir::{for_each_child, ExprId, IrDebugLocalProvenance, IrExpr, IrFile};
use std::collections::HashMap;

/// The slot of the innermost bound `$completion` in scope at each of `calls`' expressions.
pub(super) fn bound_continuation_slots(
    ir: &IrFile,
    body: ExprId,
    calls: &[ExprId],
) -> HashMap<ExprId, u32> {
    let wanted: std::collections::HashSet<ExprId> = calls.iter().copied().collect();
    let mut found = HashMap::new();
    walk(ir, body, None, &wanted, &mut found);
    found
}

fn binding_slot(ir: &IrFile, statement: ExprId) -> Option<u32> {
    match (ir.debug_local_provenance(statement), ir.expr(statement)) {
        (
            Some(IrDebugLocalProvenance::InlineLambdaContinuation { depth: 1.. }),
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            },
        ) if matches!(ir.expr(*init), IrExpr::CurrentContinuation) => Some(*index),
        _ => None,
    }
}

fn walk(
    ir: &IrFile,
    expression: ExprId,
    bound: Option<u32>,
    wanted: &std::collections::HashSet<ExprId>,
    found: &mut HashMap<ExprId, u32>,
) {
    let bound = match ir.expr(expression) {
        IrExpr::Block { stmts, .. } => stmts
            .iter()
            .find_map(|&statement| binding_slot(ir, statement))
            .or(bound),
        _ => bound,
    };
    if let (true, Some(slot)) = (wanted.contains(&expression), bound) {
        found.insert(expression, slot);
    }
    for_each_child(&ir.exprs, expression, &mut |child| {
        walk(ir, child, bound, wanted, found)
    });
}
