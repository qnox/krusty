//! Statement/value-region normalization required before coroutine state splitting.
//!
//! These rewrites preserve checked Kotlin meaning while making the consumer position explicit in
//! common IR. They neither discover suspension points nor choose a target representation.

use crate::ir::{for_each_child, ExprId, IrExpr, IrFile, IrTypeOp};
use crate::types::Ty;

/// A statement that is an implicit coercion of a value-less block is that block: the coercion only
/// retypes the `Unit` a statement discards, and a suspension inside the block belongs to a
/// statement position of its own. Inline expansion leaves such a block as the statement of a call
/// whose result type is `Unit?`. Returns the expression that stands in `expression`'s place.
pub fn unwrap_statement_block_coercions(
    ir: &mut IrFile,
    expression: ExprId,
    statement: bool,
) -> ExprId {
    let expression = match ir.exprs[expression as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if statement && matches!(ir.exprs[arg as usize], IrExpr::Block { value: None, .. }) => {
            arg
        }
        _ => expression,
    };
    match ir.exprs[expression as usize].clone() {
        IrExpr::Lambda { .. } => {}
        IrExpr::Block { mut stmts, value } => {
            for child in &mut stmts {
                *child = unwrap_statement_block_coercions(ir, *child, true);
            }
            let value = value.map(|value| unwrap_statement_block_coercions(ir, value, statement));
            ir.exprs[expression as usize] = IrExpr::Block { stmts, value };
        }
        IrExpr::When { mut branches, .. } => {
            for (_, body) in &mut branches {
                *body = unwrap_statement_block_coercions(ir, *body, statement);
            }
            if let IrExpr::When {
                branches: stored, ..
            } = &mut ir.exprs[expression as usize]
            {
                *stored = branches;
            }
        }
        IrExpr::Try {
            body,
            mut catches,
            finally,
            ..
        } => {
            let body = unwrap_statement_block_coercions(ir, body, statement);
            for catch in &mut catches {
                catch.body = unwrap_statement_block_coercions(ir, catch.body, statement);
            }
            let finally = finally.map(|f| unwrap_statement_block_coercions(ir, f, true));
            if let IrExpr::Try {
                body: stored_body,
                catches: stored_catches,
                finally: stored_finally,
                ..
            } = &mut ir.exprs[expression as usize]
            {
                *stored_body = body;
                *stored_catches = catches;
                *stored_finally = finally;
            }
        }
        IrExpr::While { body, .. } => {
            let body = unwrap_statement_block_coercions(ir, body, true);
            if let IrExpr::While { body: stored, .. } = &mut ir.exprs[expression as usize] {
                *stored = body;
            }
        }
        _ => {}
    }
    expression
}

/// Whether the statement holds an inlined suspension primitive, whose block ends in a return that
/// hands control to the caller but is resumed after: it does not end the code that follows it.
fn holds_intrinsic_suspension(ir: &IrFile, statement: ExprId) -> bool {
    if ir.intrinsic_suspension_points.contains_key(&statement) {
        return true;
    }
    if matches!(ir.exprs[statement as usize], IrExpr::Lambda { .. }) {
        return false;
    }
    let mut found = false;
    for_each_child(&ir.exprs, statement, &mut |child| {
        found = found || holds_intrinsic_suspension(ir, child);
    });
    found
}

/// `expression` seen through what only adapts its value: the implicit coercions, and the bottom
/// value that makes an expression of type `Nothing` a value. A statement that never reads the
/// value does not run either.
fn without_coercions(ir: &IrFile, mut expression: ExprId) -> ExprId {
    loop {
        match ir.exprs[expression as usize] {
            IrExpr::TypeOp {
                op: crate::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => expression = arg,
            IrExpr::BottomValue { producer, .. } => expression = producer,
            _ => return expression,
        }
    }
}

/// A statement that assigns, or returns, a block that always returns or throws is that block: the
/// assignment or return never runs. Inline expansion leaves such a statement when the expanded
/// lambda returns from the enclosing function and the inline function's result is `Nothing`; the
/// block's suspensions then belong to statement positions of their own. Traversal stops at
/// lambdas, which own another value namespace.
pub fn unwrap_diverging_assignments(ir: &mut IrFile, expression: ExprId) {
    let unwrap = |ir: &IrFile, statement: ExprId| match ir.exprs[statement as usize] {
        IrExpr::SetValue { value, .. } | IrExpr::Return(Some(value)) => {
            let block = without_coercions(ir, value);
            if matches!(ir.exprs[block as usize], IrExpr::Block { .. })
                && super::control_flow::stmt_diverges(ir, block)
                && !holds_intrinsic_suspension(ir, block)
            {
                block
            } else {
                statement
            }
        }
        _ => statement,
    };
    match ir.exprs[expression as usize].clone() {
        IrExpr::Lambda { .. } => {}
        IrExpr::Block { mut stmts, value } => {
            let mut leaves = false;
            for (position, child) in stmts.iter_mut().enumerate() {
                *child = unwrap(ir, *child);
                unwrap_diverging_assignments(ir, *child);
                if super::control_flow::stmt_diverges(ir, *child)
                    && !holds_intrinsic_suspension(ir, *child)
                {
                    // What follows a statement that always leaves is never reached. A target
                    // with no representation of it (a read of a `Nothing` local) must not see it.
                    stmts.truncate(position + 1);
                    leaves = true;
                    break;
                }
            }
            let value = if leaves { None } else { value };
            if let Some(value) = value {
                unwrap_diverging_assignments(ir, value);
            }
            ir.exprs[expression as usize] = IrExpr::Block { stmts, value };
        }
        _ => {
            let mut children = Vec::new();
            for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
            for child in children {
                unwrap_diverging_assignments(ir, child);
            }
        }
    }
}

/// Common IR retains the inferred expression type even when a `try` occurs in a statement region.
/// Suspension normalization needs the consumer fact explicitly: only statement-position tries may
/// discard branch values and become `Unit`; a try used by a return, assignment, call argument, or
/// another value consumer keeps its checked result unchanged.
pub fn normalize_statement_try_results(ir: &mut IrFile, expression: ExprId, statement: bool) {
    match ir.exprs[expression as usize].clone() {
        IrExpr::Lambda { .. } => {}
        IrExpr::Block { stmts, value } => {
            for child in stmts {
                normalize_statement_try_results(ir, child, true);
            }
            if let Some(value) = value {
                normalize_statement_try_results(ir, value, statement);
            }
        }
        IrExpr::When { branches, .. } => {
            for (condition, body) in branches {
                if let Some(condition) = condition {
                    normalize_statement_try_results(ir, condition, false);
                }
                normalize_statement_try_results(ir, body, statement);
            }
        }
        IrExpr::Try {
            body,
            catches,
            finally,
            ..
        } => {
            if statement {
                if let IrExpr::Try { result, .. } = &mut ir.exprs[expression as usize] {
                    *result = Ty::Unit;
                }
                // The node now produces nothing; a type recorded beside it, such as the
                // erased `T` of an expanded inline body, would claim a value to discard.
                ir.set_logical_type(expression, Ty::Unit);
            }
            for region in std::iter::once(body)
                .chain(catches.into_iter().map(|catch| catch.body))
                .chain(finally)
            {
                normalize_statement_try_results(ir, region, statement);
            }
        }
        IrExpr::While {
            cond, body, update, ..
        } if statement => {
            normalize_statement_try_results(ir, cond, false);
            normalize_statement_try_results(ir, body, true);
            if let Some(update) = update {
                normalize_statement_try_results(ir, update, true);
            }
        }
        IrExpr::TypeOp { arg, .. } if statement => {
            normalize_statement_try_results(ir, arg, true);
        }
        _ => {}
    }
}

/// A loop/protected-region body is a statement region even when common lowering preserved a tail
/// expression as the block value. Evaluate that value for effect before state splitting.
pub(super) fn demote_block_value_to_statement(ir: &mut IrFile, block: ExprId) {
    let IrExpr::Block {
        mut stmts,
        value: Some(value),
    } = ir.exprs[block as usize].clone()
    else {
        return;
    };
    stmts.push(value);
    ir.exprs[block as usize] = IrExpr::Block { stmts, value: None };
}

/// Rewrite each `Variable { init: Block { stmts: prelude, value: Some(inner) } }` into the
/// `prelude` statements followed by `Variable { init: inner }`. Elvis and primitive safe-call elvis
/// lower to such a block-valued initializer; lifting it exposes the inner conditional to the
/// state-machine flattener. Traversal stops at lambdas, which own another value namespace.
pub fn normalize_block_inits(ir: &mut IrFile, expression: ExprId) {
    if matches!(ir.exprs[expression as usize], IrExpr::Lambda { .. }) {
        return;
    }
    if let IrExpr::Block { stmts, value } = ir.exprs[expression as usize].clone() {
        let mut out: Vec<ExprId> = Vec::with_capacity(stmts.len());
        let mut changed = false;
        for statement in stmts {
            if let IrExpr::Variable {
                index,
                ref ty,
                init: Some(init),
                named,
            } = ir.exprs[statement as usize].clone()
            {
                if let IrExpr::Block {
                    stmts: prelude,
                    value: inner_value,
                } = ir.exprs[init as usize].clone()
                {
                    if ir.intrinsic_suspension_points.contains_key(&init) {
                        out.push(statement);
                        continue;
                    }
                    let inner = match inner_value {
                        Some(inner) => Some(inner),
                        None if *ty == Ty::Unit => Some(ir.add_expr(IrExpr::UnitInstance)),
                        None => None,
                    };
                    if let Some(inner) = inner {
                        out.extend(prelude);
                        out.push(ir.add_expr(IrExpr::Variable {
                            index,
                            ty: *ty,
                            init: Some(inner),
                            named,
                        }));
                        changed = true;
                        continue;
                    }
                }
            }
            out.push(statement);
        }
        ir.exprs[expression as usize] = IrExpr::Block { stmts: out, value };
        if changed {
            normalize_block_inits(ir, expression);
            return;
        }
    }
    let mut children = Vec::new();
    for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
    for child in children {
        normalize_block_inits(ir, child);
    }
}

/// A statement-shaped conditional used as a `Unit` value leaves nothing on the operand stack.
/// Split it into the conditional statement followed by the semantic `Unit` singleton before the
/// state-machine emitter assigns or returns the value.
pub fn split_unit_conditional_returns(ir: &mut IrFile, body: ExprId, unit_ret: bool) {
    let unwrap_when = |ir: &IrFile, mut expression: ExprId| {
        while let IrExpr::TypeOp { arg, .. } = ir.exprs[expression as usize] {
            expression = arg;
        }
        matches!(ir.exprs[expression as usize], IrExpr::When { .. }).then_some(expression)
    };
    let IrExpr::Block { stmts, value } = ir.exprs[body as usize].clone() else {
        return;
    };
    let mut out = Vec::with_capacity(stmts.len() + 1);
    let mut changed = false;
    for statement in stmts {
        match ir.exprs[statement as usize].clone() {
            IrExpr::Return(Some(value)) if unit_ret => {
                if let Some(conditional) = unwrap_when(ir, value) {
                    out.push(conditional);
                    let unit = ir.add_expr(IrExpr::UnitInstance);
                    out.push(ir.add_expr(IrExpr::Return(Some(unit))));
                    changed = true;
                    continue;
                }
            }
            IrExpr::Variable {
                index,
                ty,
                init: Some(init),
                named,
            } if ty == Ty::Unit => {
                if let Some(conditional) = unwrap_when(ir, init) {
                    out.push(conditional);
                    let unit = ir.add_expr(IrExpr::UnitInstance);
                    out.push(ir.add_expr(IrExpr::Variable {
                        index,
                        ty,
                        init: Some(unit),
                        named,
                    }));
                    changed = true;
                    continue;
                }
            }
            _ => {}
        }
        out.push(statement);
    }
    if changed {
        ir.exprs[body as usize] = IrExpr::Block { stmts: out, value };
    }
}
