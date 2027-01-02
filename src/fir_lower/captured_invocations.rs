//! Which invocations in a lambda body call a function value the lambda captured.

use crate::fx_hash::HashSet;
use crate::ir::{ExprId, IrExpr, IrFile};

/// Record on every suspend invocation under `roots` whether its function value is one of
/// `captured`, the value slots that hold the lambda's immutable captures of a suspend function
/// type, or a local copy of one. `roots` are the lambda body's statements. A lambda written in
/// them has its own function, and its own captures.
pub(super) fn mark(ir: &mut IrFile, roots: &[ExprId], captured: HashSet<u32>) {
    if captured.is_empty() {
        return;
    }
    let mut expressions = Vec::new();
    let mut pending = roots.to_vec();
    while let Some(expression) = pending.pop() {
        expressions.push(expression);
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    let mut holders = captured;
    let reads = |ir: &IrFile, holders: &HashSet<u32>, value: ExprId| matches!(ir.expr(value), IrExpr::GetValue(slot) if holders.contains(slot));
    // A copy of a copy is found on a later round, whichever order the body is walked in.
    loop {
        let copies: Vec<u32> = expressions
            .iter()
            .filter_map(|&expression| match ir.expr(expression) {
                IrExpr::Variable {
                    index,
                    init: Some(init),
                    ..
                } if !holders.contains(index) && reads(ir, &holders, *init) => Some(*index),
                _ => None,
            })
            .collect();
        if copies.is_empty() {
            break;
        }
        holders.extend(copies);
    }
    for expression in expressions {
        let IrExpr::InvokeFunction { func, .. } = ir.expr(expression) else {
            continue;
        };
        if !ir.suspend_calls.contains_key(&expression) || !reads(ir, &holders, *func) {
            continue;
        }
        if let IrExpr::InvokeFunction {
            captured_callee, ..
        } = &mut ir.exprs[expression as usize]
        {
            *captured_callee = true;
        }
    }
}

/// Drop captured-invocation marks on a suspend functional-interface lambda, whose method is never
/// inlined.
pub(super) fn unmark_suspend_lambda(ir: &mut IrFile, expression: ExprId) {
    if let IrExpr::Lambda { impl_fn, .. } = ir.exprs[expression as usize] {
        if let Some(body) = ir.functions[impl_fn as usize].body {
            ir.unmark_captured_invocations(body);
        }
    }
}
