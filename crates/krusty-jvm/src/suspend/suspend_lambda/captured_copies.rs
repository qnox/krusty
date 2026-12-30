//! kotlinc binds each value an inline lambda captures to a local of the inlining call
//! (`putCapturedToLocalVal`) unless the value is already one. A suspend lambda's captured values
//! are fields of its class, so an inline lambda written in its body reads a copy of each, taken
//! once after the call's operands and before the callee's frame opens.

use krusty::ir::{ClassId, ExprId, IrDebugLocalProvenance, IrExpr, IrFile};
use krusty::types::Ty;

/// The captured field `expression` reads, when it is a read of one of the lambda class's captures
/// that takes a copy.
fn captured_field(
    ir: &IrFile,
    expression: ExprId,
    class: ClassId,
    captured: &[Option<Ty>],
) -> Option<u32> {
    match ir.expr(expression) {
        IrExpr::GetField {
            receiver,
            class: owner,
            index,
        } if *owner == class
            && captured.get(*index as usize).is_some_and(Option::is_some)
            && matches!(ir.expr(*receiver), IrExpr::GetValue(0)) =>
        {
            Some(*index)
        }
        _ => None,
    }
}

/// Every read of a captured field under `root`, in evaluation order.
fn captured_reads(
    ir: &IrFile,
    root: ExprId,
    class: ClassId,
    captured: &[Option<Ty>],
    reads: &mut Vec<(ExprId, u32)>,
) {
    if let Some(index) = captured_field(ir, root, class, captured) {
        reads.push((root, index));
        return;
    }
    let mut children = Vec::new();
    krusty::ir::for_each_child(&ir.exprs, root, &mut |child| children.push(child));
    for child in children {
        captured_reads(ir, child, class, captured, reads);
    }
}

/// Whether `declaration` binds a parameter of a spliced lambda to its argument. kotlinc stores those
/// when the lambda's code starts, after the copies of what the lambda captures.
fn binds_lambda_parameter(ir: &IrFile, declaration: ExprId) -> bool {
    matches!(
        ir.debug_local_provenance(declaration),
        Some(
            IrDebugLocalProvenance::InlineLambdaReceiver { .. }
                | IrDebugLocalProvenance::InlineLambdaParameter { .. }
                | IrDebugLocalProvenance::InlineLambdaContextParameter { .. }
                | IrDebugLocalProvenance::InlineLambdaContinuation { .. }
                | IrDebugLocalProvenance::InlineCallableReferenceParameter { .. }
        )
    )
}

/// One past the highest value index declared or read under `root`.
fn next_free_value(ir: &IrFile, root: ExprId) -> u32 {
    krusty::ir::value_namespace_expressions(ir, root)
        .into_iter()
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. } => Some(*index + 1),
            IrExpr::Try { catches, .. } => catches.iter().map(|catch| catch.var + 1).max(),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// A suspend lambda's own captures are fields of its class, not values an inlined lambda took, so
/// the invocations its body writes itself are marked once. Those of a lambda expanded in it keep
/// their mark: that lambda captured the value.
pub(super) fn unmark_own_invocations(ir: &mut IrFile, body: ExprId) {
    let mut pending = vec![body];
    while let Some(expression) = pending.pop() {
        if let IrExpr::Block { stmts, .. } = ir.expr(expression) {
            if stmts
                .iter()
                .any(|&statement| matches!(ir.expr(statement), IrExpr::InlineFrameMarker))
            {
                continue;
            }
        }
        if let IrExpr::InvokeFunction {
            captured_callee, ..
        } = &mut ir.exprs[expression as usize]
        {
            *captured_callee = false;
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
}

/// Give every inline expansion under `body` a local copy of each captured field its code reads.
/// The outermost expansion takes the copy; an expansion nested in it reads the local.
pub(super) fn copy_captures_for_inline_expansions(
    ir: &mut IrFile,
    body: ExprId,
    class: ClassId,
    captured_types: &[Option<Ty>],
    first_free: u32,
) {
    if captured_types.is_empty() {
        return;
    }
    let mut next = first_free.max(next_free_value(ir, body));
    let mut pending = vec![body];
    while let Some(root) = pending.pop() {
        if let IrExpr::Block { stmts, .. } = ir.expr(root) {
            if let Some(marker) = stmts
                .iter()
                .position(|&statement| matches!(ir.expr(statement), IrExpr::InlineFrameMarker))
            {
                let frame = stmts[marker..].to_vec();
                let mut reads = Vec::new();
                for &statement in &frame {
                    captured_reads(ir, statement, class, captured_types, &mut reads);
                }
                if let IrExpr::Block {
                    value: Some(value), ..
                } = ir.expr(root)
                {
                    let value = *value;
                    captured_reads(ir, value, class, captured_types, &mut reads);
                }
                let mut copies = Vec::new();
                let mut locals: Vec<(u32, u32)> = Vec::new();
                for &(_, index) in &reads {
                    if locals.iter().any(|&(field, _)| field == index) {
                        continue;
                    }
                    let local = next;
                    next += 1;
                    locals.push((index, local));
                    let ty = captured_types[index as usize].expect("a read names a copied capture");
                    let this = ir.add_expr(IrExpr::GetValue(0));
                    let read = ir.add_expr(IrExpr::GetField {
                        receiver: this,
                        class,
                        index,
                    });
                    let declaration = ir.add_expr(IrExpr::Variable {
                        index: local,
                        ty,
                        init: Some(read),
                        named: false,
                    });
                    ir.call_operand_bindings.insert(declaration);
                    copies.push(declaration);
                }
                for &(expression, index) in &reads {
                    let local = locals
                        .iter()
                        .find(|&&(field, _)| field == index)
                        .map(|&(_, local)| local)
                        .expect("every read has a copy");
                    ir.exprs[expression as usize] = IrExpr::GetValue(local);
                }
                let at = match ir.expr(root) {
                    IrExpr::Block { stmts, .. } => stmts[..marker]
                        .iter()
                        .position(|&statement| binds_lambda_parameter(ir, statement))
                        .unwrap_or(marker),
                    _ => marker,
                };
                if let IrExpr::Block { stmts, .. } = &mut ir.exprs[root as usize] {
                    stmts.splice(at..at, copies);
                }
            }
        }
        krusty::ir::for_each_child(&ir.exprs, root, &mut |child| pending.push(child));
    }
}
