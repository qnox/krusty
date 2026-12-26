//! The composable lambda a function returns as its result: where it sits and which lambda it is.

use super::*;

/// Where a composable lambda is used, which the wrapper kotlinc's `ComposerLambdaMemoization`
/// gives it replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::plugins::compose) enum LambdaSite {
    /// An argument of the call.
    Argument(ExprId),
    /// The operand of the `return`, the result of a function whose type is composable.
    Returned(ExprId),
}

impl LambdaSite {
    /// The call that takes the lambda, if it is an argument.
    pub(in crate::plugins::compose) fn call(self) -> Option<ExprId> {
        match self {
            LambdaSite::Argument(call) => Some(call),
            LambdaSite::Returned(_) => None,
        }
    }
}

/// The composable lambda `function` returns as its result, which the transform wraps where the
/// function returns it.
pub(super) fn returned_lambda(
    ir: &IrFile,
    function: FunId,
    composable: TypeName,
) -> Option<LambdaArgument> {
    composable_return_arity(ir, function, composable)?;
    returned_lambda_of(ir, function)
}

/// The lambda `function`, whose result is a composable function type, returns.
pub(super) fn returned_lambda_of(ir: &IrFile, function: FunId) -> Option<LambdaArgument> {
    let body = function_body(ir, function).or_else(|| expression_body(ir, function))?;
    let returned = *body.statements.last()?;
    let IrExpr::Return(Some(result)) = ir.exprs[returned as usize] else {
        return None;
    };
    let IrExpr::Lambda {
        impl_fn, captures, ..
    } = &ir.exprs[result as usize]
    else {
        return None;
    };
    let declared = ir.functions[function as usize].ret;
    Some(LambdaArgument {
        site: LambdaSite::Returned(returned),
        lambda: result,
        implementation: *impl_fn,
        captures: !captures.is_empty(),
        parameter: 0,
        signature: anonymous_signature_of(Some(declared)),
        receiver: matches!(declared.kind(), TyKind::Fun(signature) if signature.has_receiver),
    })
}
