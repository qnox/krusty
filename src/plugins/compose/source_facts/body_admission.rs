//! Source body forms admitted by Compose's existing placement and group plans.

use crate::fx_hash::HashSet;
use crate::ir::{ExprId, FunId, IrExpr, IrFile};

use super::{function_body, plain_lambdas, FunctionBody, LambdaArgument, LocalCallback};

/// An expression in a composable body the transform does not handle yet: an early `return`, which
/// must end the group first, a lambda other than the composable `passed` to its calls, whose
/// lifted name the group's own lambda would share, or one of those that captures anything but a
/// value parameter. `lambdas` says which of the body's parameters are
/// composable `() -> Unit` values, which a lambda calling them would have to pass its composer.
pub(super) fn unsupported_body_expression(
    ir: &IrFile,
    block: ExprId,
    uses: BodyLambdaUses<'_>,
) -> Option<&'static str> {
    unsupported_body_roots(ir, vec![block], uses)
}

/// The lambdas a composable body passes or binds, and what its parameters and inlined lambdas are.
pub(super) type BodyLambdaUses<'a> = (
    &'a [LambdaArgument],
    &'a [LocalCallback],
    &'a [Option<u32>],
    &'a HashSet<ExprId>,
);

pub(super) fn unsupported_body_roots(
    ir: &IrFile,
    roots: Vec<ExprId>,
    (passed, bindings, lambdas, inlined): BodyLambdaUses<'_>,
) -> Option<&'static str> {
    // A lambda kotlinc leaves un-memoized stays as written, numbered before the group's own.
    let handled = passed
        .iter()
        .map(|argument| argument.lambda)
        .chain(bindings.iter().map(|callback| callback.lambda))
        .chain(inlined.iter().copied())
        .collect::<HashSet<_>>();
    let unmemoized = roots
        .iter()
        .flat_map(|&root| plain_lambdas::plain_lambdas(ir, root, &handled, true))
        .filter(|fact| {
            matches!(
                fact.memoization,
                plain_lambdas::LambdaMemoization::Skipped(_)
            )
        })
        .map(|fact| fact.lambda)
        .collect::<HashSet<_>>();
    let mut pending = roots;
    while let Some(expression) = pending.pop() {
        match &ir.exprs[expression as usize] {
            IrExpr::Return(_) => return Some("a `return` in a composable function"),
            IrExpr::Lambda { captures, .. }
                if passed.iter().any(|argument| argument.lambda == expression)
                    || bindings
                        .iter()
                        .any(|callback| callback.lambda == expression) =>
            {
                for &capture in captures {
                    match ir.exprs[capture as usize] {
                        IrExpr::GetValue(index)
                            if lambdas.get(index as usize).is_some_and(Option::is_some) =>
                        {
                            return Some(
                                "a composable lambda that captures a composable lambda parameter",
                            );
                        }
                        IrExpr::GetValue(_) => {}
                        _ => return Some("a composable lambda that captures anything but a value"),
                    }
                }
            }
            // A lambda an inline library composable inlines runs in place and is never emitted.
            IrExpr::Lambda { .. } if inlined.contains(&expression) => {}
            IrExpr::Lambda { .. } if unmemoized.contains(&expression) => {}
            IrExpr::Lambda { .. } => return Some("a lambda in a composable function"),
            _ => crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child)),
        }
    }
    None
}

/// A result lambda has the callable's own return. Its value must be evaluated inside the group.
pub(in crate::plugins::compose) fn result_lambda_body(
    ir: &IrFile,
    function: FunId,
) -> Option<FunctionBody> {
    let root = ir.functions[function as usize].body?;
    let IrExpr::Block { stmts, value: None } = ir.expr(root) else {
        return None;
    };
    let body = if matches!(ir.expr(*stmts.last()?), IrExpr::Return(Some(_))) {
        FunctionBody {
            block: root,
            statements: stmts.clone(),
        }
    } else {
        function_body(ir, function)?
    };
    let last = *body.statements.last()?;
    (matches!(ir.expr(last), IrExpr::Return(Some(_)))
        && ir
            .checked_return_depths
            .get(&last)
            .is_none_or(|&depth| depth == 0))
    .then_some(body)
}

/// A statement's evaluated value, without any control-flow or callable boundary.
pub(super) fn statement_value(ir: &IrFile, statement: ExprId) -> ExprId {
    match ir.expr(statement) {
        IrExpr::Variable {
            init: Some(init), ..
        } => *init,
        _ => statement,
    }
}
