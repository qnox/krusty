//! Checked return realization at local-callable boundaries.
//!
//! A materialized callable and its inline template have different control-flow ownership. A
//! depth-zero return is a real return in the callable method, but exits only that invocation after
//! the callable is spliced. Deeper returns cross one lexical callable boundary. This module turns
//! those already-checked depths into structural common IR once, before an inline template is
//! published to any source or backend inliner.

use crate::ir::{ExprId, IrConst, IrExpr, IrFile};
use crate::types::Ty;

/// Return nodes remain ordinary common IR in a materialized callable. This sparse checked fact is
/// consumed when its private inline-template copy crosses the callable boundary. A nested lambda's
/// inline template is spliced inside this body wherever it is inlined, so a return it still carries
/// (one its own boundary already moved a frame nearer) crosses this boundary too; its separately
/// materialized implementation is not part of this body.
pub(super) fn reachable_checked_returns(ir: &IrFile, root: ExprId) -> Vec<(ExprId, u32)> {
    returns_by_body(ir, root)
        .into_iter()
        .map(|found| (found.returned, found.depth))
        .collect()
}

/// A checked return reachable from a callable's body, and whether a nested lambda body holds it.
pub(super) struct ReachableReturn {
    pub(super) returned: ExprId,
    pub(super) depth: u32,
    /// The return sits in the template of a lambda nested in the body, which numbers its values
    /// separately: it cannot name the body's values.
    pub(super) nested: bool,
}

/// [`reachable_checked_returns`], with whether each return sits in a nested lambda's template.
pub(super) fn returns_by_body(ir: &IrFile, root: ExprId) -> Vec<ReachableReturn> {
    let mut out = Vec::new();
    let mut seen = crate::fx_hash::HashSet::default();
    let mut pending = vec![(root, false)];
    while let Some((expression, nested)) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let Some(depth) = ir.checked_return_depths.get(&expression).copied() {
            out.push(ReachableReturn {
                returned: expression,
                depth,
                nested,
            });
        }
        if let IrExpr::Lambda {
            captures,
            inline_body,
            ..
        } = ir.expr(expression)
        {
            pending.extend(captures.iter().map(|&capture| (capture, nested)));
            pending.extend(inline_body.map(|body| (body, true)));
            continue;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
            pending.push((child, nested))
        });
    }
    out
}

/// Prepare the value-producing template for one inline-callable boundary. Local returns become a
/// labelled structural exit; non-local returns remain ordinary returns and move one lexical frame
/// nearer their checked target. Consumers clone this prepared template without repeating either
/// decision.
pub(super) fn prepare_inline_template(
    ir: &mut IrFile,
    root: ExprId,
    result: Ty,
    value_needed: bool,
    next_temporary: &mut u32,
) -> Option<ExprId> {
    let returns = returns_by_body(ir, root);
    let owns_returns = returns.iter().any(|found| found.depth == 0);
    record_evaluated_result_end(ir, root, owns_returns);
    let returns = returns
        .into_iter()
        .filter(|found| crate::inline_expansion::leaves_inline_frame(ir, found.returned))
        .collect::<Vec<_>>();
    if !owns_returns {
        return Some(root);
    }

    let label = format!("$fir_inline_return_{root}");
    let result_slot = (value_needed && result != Ty::Unit).then(|| {
        let slot = *next_temporary;
        *next_temporary = (*next_temporary)
            .checked_add(1)
            .expect("too many FIR temporaries");
        slot
    });
    for found in returns {
        let IrExpr::Return(value) = ir.expr(found.returned).clone() else {
            return None;
        };
        ir.exprs[found.returned as usize] = crate::inline_expansion::frame_exit(
            ir,
            &label,
            result_slot,
            found.nested,
            value,
            found.returned,
        );
    }

    let mut frame_statements = Vec::new();
    if let Some(slot) = result_slot {
        let initial = ir.add_expr(IrExpr::Const(IrConst::zero_for_value_type(result)));
        let declaration = ir.add_expr(IrExpr::Variable {
            index: slot,
            ty: result,
            init: Some(initial),
            named: false,
        });
        ir.inline_return_frames.insert(declaration, label.clone());
        frame_statements.push(declaration);
    }
    let mut body_statements = if let Some(slot) = result_slot {
        vec![ir.add_expr(IrExpr::SetValue {
            var: slot,
            value: root,
        })]
    } else {
        vec![root]
    };
    body_statements.push(ir.add_expr(IrExpr::Break {
        label: Some(label.clone()),
        inline_return: false,
    }));
    let body = ir.add_expr(IrExpr::Block {
        stmts: body_statements,
        value: None,
    });
    let true_value = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
    let frame_loop = ir.add_expr(IrExpr::While {
        cond: true_value,
        body,
        update: None,
        post_test: false,
        label: Some(label.clone()),
        inline_return_frame: true,
    });
    // A value frame is recorded on its result declaration above. A `Unit` frame has no
    // declaration; record it on the loop so a backend can tell this exit from a source `while`.
    if result_slot.is_none() {
        ir.inline_return_frames.insert(frame_loop, label.clone());
    }
    frame_statements.push(frame_loop);
    let value = match result_slot {
        Some(slot) => Some(ir.add_expr(IrExpr::GetValue(slot))),
        None if value_needed => Some(ir.add_expr(IrExpr::UnitInstance)),
        None => None,
    };
    let frame = ir.add_expr(IrExpr::Block {
        stmts: frame_statements,
        value,
    });
    let frame_type = if result_slot.is_some() {
        result
    } else {
        Ty::Unit
    };
    ir.set_logical_type(frame, frame_type);
    // The frame replaces the body at its place, so the lambda's closing brace stays reachable
    // from it.
    if let Some(end) = ir.end_line(root) {
        ir.set_end_line(frame, end);
    }
    Some(frame)
}

/// Record the end line reached only by evaluating an inline template's implicit result. The
/// result may sit under source blocks that own preceding statements and locals; their own closing
/// lines are not the result's end. A backend consumes this sparse decision after emitting the
/// exact result expression, before any local-return paths rejoin it.
///
/// A template that owns local returns is wrapped in a frame, and the frame's own value is a read of
/// its result slot that ends on no line: the closing line of the evaluated result, even where it
/// repeats the template's, is marked inside the frame, before the local returns rejoin.
fn record_evaluated_result_end(ir: &mut IrFile, root: ExprId, framed: bool) {
    let template_end = ir.end_line(root);
    let mut result = root;
    while let IrExpr::Block {
        value: Some(inner), ..
    } = ir.expr(result)
    {
        result = *inner;
    }
    if let Some(line) = ir.end_line(result).filter(|line| {
        *line != 0
            && (framed || Some(*line) != template_end)
            && ir.source_line(result).is_some_and(|start| start != *line)
    }) {
        ir.mark_evaluated_result_end_line(result, line);
    }
}

/// Lambda implementation methods return language `Unit` through a value carrier. Make every
/// checked local bare return produce that value just as the implicit epilogue does. Ordinary
/// Unit-returning source functions call this with `unit_as_value == false` and retain a void return.
pub(super) fn materialize_unit_callable_returns(ir: &mut IrFile, roots: &[ExprId]) {
    for root in roots {
        for (returned, depth) in reachable_checked_returns(ir, *root) {
            if depth != 0 || !matches!(ir.expr(returned), IrExpr::Return(None)) {
                continue;
            }
            let unit = ir.add_expr(IrExpr::UnitInstance);
            ir.exprs[returned as usize] = IrExpr::Return(Some(unit));
        }
    }
}
