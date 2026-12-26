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
    if composable_return_arity(ir, function, composable).is_none() {
        return Vec::new();
    }
    returned_lambdas_of(ir, function)
}

/// The lambdas `function`, whose result is a composable function type, returns.
pub(super) fn returned_lambdas_of(ir: &IrFile, function: FunId) -> Vec<LambdaArgument> {
    let mut found = Vec::new();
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

/// The lambda `function` returns directly, as a getter does: the only lambda its result holds, at
/// its `return`.
pub(super) fn returned_lambda_of(ir: &IrFile, function: FunId) -> Option<LambdaArgument> {
    let mut found = returned_lambdas_of(ir, function);
    match found.as_slice() {
        [only] if matches!(only.site, LambdaSite::Returned(_)) => found.pop(),
        _ => None,
    }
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

/// The container now yields the replacement, whose type is the function the lambda became.
pub(super) fn replace_chosen(
    ir: &mut IrFile,
    container: ExprId,
    lambda: ExprId,
    replacement: ExprId,
) {
    match &mut ir.exprs[container as usize] {
        IrExpr::Block {
            value: Some(value), ..
        } if *value == lambda => *value = replacement,
        IrExpr::When { branches, .. } => {
            let (_, result) = branches
                .iter_mut()
                .find(|(_, result)| *result == lambda)
                .expect("the `when` chooses the lambda");
            *result = replacement;
        }
        _ => unreachable!("a chosen composable lambda is a result of its container"),
    }
    if let Some(ty) = ir.checked_type(replacement) {
        retype_result(ir, container, ty);
    }
}

/// `result` yields the function type the lambda became: so does every `if` and block that yields
/// it, and every coercion of one to the type it was written at.
fn retype_result(ir: &mut IrFile, result: ExprId, ty: Ty) {
    ir.set_logical_type(result, ty);
    if ir.physical_type(result).is_some() {
        ir.set_physical_type(result, ty);
    }
    if let Some(recorded) = ir.whens.exhaustive.get_mut(&result) {
        *recorded = ty;
    }
    for expression in 0..ir.exprs.len() {
        let parent = ExprId::try_from(expression).expect("too many expressions");
        match &mut ir.exprs[expression] {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *arg == result => {
                *type_operand = ty;
                ir.set_logical_type(parent, ty);
            }
            IrExpr::Block {
                value: Some(value), ..
            } if *value == result => retype_result(ir, parent, ty),
            IrExpr::When { branches, .. }
                if branches.iter().any(|(_, branch)| *branch == result) =>
            {
                retype_result(ir, parent, ty);
            }
            _ => {}
        }
    }
}
