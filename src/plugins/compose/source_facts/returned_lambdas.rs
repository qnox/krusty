//! The composable lambda a function returns as its result: where it sits and which lambda it is.

use super::*;
use crate::ir::IrWhenOrigin;

/// Where a composable lambda is used, which the wrapper kotlinc's `ComposerLambdaMemoization`
/// gives it replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::plugins::compose) enum LambdaSite {
    /// An argument of the call.
    Argument(ExprId),
    /// The operand of the `return`, the result of a function whose type is composable.
    Returned(ExprId),
    /// A result the function's `if` or `when` chooses, or the value of a block that does: the
    /// expression holding the lambda as that result.
    Chosen(ExprId),
}

impl LambdaSite {
    /// The call that takes the lambda, if it is an argument.
    pub(in crate::plugins::compose) fn call(self) -> Option<ExprId> {
        match self {
            LambdaSite::Argument(call) => Some(call),
            LambdaSite::Returned(_) | LambdaSite::Chosen(_) => None,
        }
    }
}

/// The composable lambdas `function` returns as its result, which the transform wraps where the
/// function returns them: the lambda itself, or each lambda an `if` or `when` among its results
/// chooses.
pub(super) fn returned_lambdas(
    ir: &IrFile,
    function: FunId,
    composable: TypeName,
) -> Vec<LambdaArgument> {
    let mut found = Vec::new();
    if composable_return_arity(ir, function, composable).is_none() {
        return found;
    }
    let Some(body) = function_body(ir, function).or_else(|| expression_body(ir, function)) else {
        return found;
    };
    let Some(&returned) = body.statements.last() else {
        return found;
    };
    let IrExpr::Return(Some(result)) = ir.exprs[returned as usize] else {
        return found;
    };
    collect_results(
        ir,
        function,
        (LambdaSite::Returned(returned), result),
        &[],
        &mut found,
    );
    found
}

/// The lambdas that `result` is or chooses among, held where `site` says.
fn collect_results(
    ir: &IrFile,
    function: FunId,
    (site, result): (LambdaSite, ExprId),
    scopes: &[&'static str],
    found: &mut Vec<LambdaArgument>,
) {
    match &ir.exprs[result as usize] {
        IrExpr::Lambda {
            impl_fn, captures, ..
        } => {
            let declared = ir.functions[function as usize].ret;
            found.push(LambdaArgument {
                site,
                lambda: result,
                implementation: *impl_fn,
                captures: !captures.is_empty(),
                parameter: 0,
                signature: anonymous_signature_of(Some(declared)),
                receiver: matches!(declared.kind(), TyKind::Fun(signature) if signature.has_receiver),
                scopes: scopes.to_vec(),
            });
        }
        // kotlinc's durable keys enter the `if`, then the branch (`branch` for the condition's,
        // `else` for the other) and no scope for the braces. Another form of `when` is not keyed
        // here, so its lambdas stay unplaced.
        IrExpr::When {
            branches,
            origin: IrWhenOrigin::If,
        } => {
            if !matches!(branches.as_slice(), [(Some(_), _), (None, _)]) {
                return;
            }
            for (&(condition, branch), name) in branches.iter().zip(["branch", "else"]) {
                debug_assert_eq!(condition.is_some(), name == "branch");
                let scopes = [scopes, &["if", name]].concat();
                collect_results(
                    ir,
                    function,
                    (LambdaSite::Chosen(result), branch),
                    &scopes,
                    found,
                );
            }
        }
        IrExpr::Block {
            value: Some(value), ..
        } => collect_results(
            ir,
            function,
            (LambdaSite::Chosen(result), *value),
            scopes,
            found,
        ),
        _ => {}
    }
}
