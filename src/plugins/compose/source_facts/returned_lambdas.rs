//! The composable lambda a function returns as its result: where it sits and which lambda it is.

use super::callback_parameters::anonymous_signature_of;
use super::*;

/// Where a composable lambda is used, which the wrapper kotlinc's `ComposerLambdaMemoization`
/// gives it replaces.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::plugins::compose) enum LambdaSite {
    /// An argument of the call.
    Argument(ExprId),
    /// The operand of the `return`, the result of a function whose type is composable.
    Returned(ExprId),
    /// The initializer of a local the transform retypes to a composable function type.
    Binding(CallbackBinding),
}

impl LambdaSite {
    /// The call that takes the lambda, if it is an argument.
    pub(in crate::plugins::compose) fn call(&self) -> Option<ExprId> {
        match self {
            LambdaSite::Argument(call) => Some(*call),
            LambdaSite::Returned(_) | LambdaSite::Binding(_) => None,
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
        result: match declared.kind() {
            TyKind::Fun(signature) => signature.ret,
            _ => Ty::Unit,
        },
    })
}

/// The qualified name and `signatureString` of a package property's getter, which a composable
/// lambda it returns is keyed by.
pub(super) fn getter_lambda_names(
    package: &str,
    property: &str,
    ret: (Ty, Option<u32>),
) -> (String, String) {
    let name = format!("<get-{property}>");
    let qualified = if package.is_empty() {
        name
    } else {
        format!("{package}.{name}")
    };
    let signature = signature_string(&format!("$get-{property}$"), None, std::iter::empty(), ret);
    (qualified, signature)
}

/// A getter that is not composable and returns a composable lambda: it takes no parameter.
pub(super) fn getter_lambda_taker(getter: FunId) -> LambdaTaker {
    LambdaTaker {
        function: getter,
        parameters: Vec::new(),
        returns_lambda: true,
        inferred_target: None,
    }
}
