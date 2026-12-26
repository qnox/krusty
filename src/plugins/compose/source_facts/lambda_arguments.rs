//! The lambdas a composable call passes to composable lambda parameters, and what describes the
//! parameters they are passed to.

use super::*;

/// A lambda passed to a composable lambda parameter of a composable call.
pub(super) struct LambdaArgument {
    pub(super) site: LambdaSite,
    pub(super) lambda: ExprId,
    pub(super) implementation: FunId,
    /// Whether it captures values.
    pub(super) captures: bool,
    /// The callee's parameter it is passed to; zero for a returned lambda.
    pub(super) parameter: u32,
    /// The anonymous function's `signatureString`, which its durable key names it by.
    pub(super) signature: String,
    /// Whether its first parameter is the receiver of its function type.
    pub(super) receiver: bool,
}

/// The lambdas `direct`'s calls pass to composable lambda parameters of a function of the file or of
/// a library.
pub(super) fn lambda_arguments(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    direct: &[ExprId],
    composable: TypeName,
) -> Vec<LambdaArgument> {
    let mut arguments = Vec::new();
    for &call in direct {
        let IrExpr::Call { callee, args, .. } = &ir.exprs[call as usize] else {
            continue;
        };
        for (parameter, argument) in supplied_arguments(callee, args) {
            if let IrExpr::Lambda {
                impl_fn, captures, ..
            } = &ir.exprs[argument as usize]
            {
                if composable_lambda_parameter(ir, source, callee, parameter, composable) {
                    arguments.push(LambdaArgument {
                        site: LambdaSite::Argument(call),
                        lambda: argument,
                        implementation: *impl_fn,
                        captures: !captures.is_empty(),
                        parameter,
                        signature: anonymous_signature(ir, callee, parameter),
                        receiver: has_receiver(ir, callee, parameter),
                    });
                }
            }
        }
    }
    arguments
}

/// The function type parameter `parameter` of `callee` declares.
fn declared_function_type(ir: &IrFile, callee: &Callee, parameter: u32) -> Option<Ty> {
    match callee {
        Callee::External { params, .. } => params.get(parameter as usize).copied(),
        _ => callee
            .source_function()
            .and_then(|function| {
                ir.functions[function as usize]
                    .params
                    .get(parameter as usize)
            })
            .copied(),
    }
}

/// Whether the function type parameter `parameter` of `callee` declares has a receiver.
pub(super) fn has_receiver(ir: &IrFile, callee: &Callee, parameter: u32) -> bool {
    declared_function_type(ir, callee, parameter)
        .is_some_and(|ty| matches!(ty.kind(), TyKind::Fun(signature) if signature.has_receiver))
}

/// `IrSimpleFunction.signatureString()` of the anonymous function a lambda passed to parameter
/// `parameter` of `callee` lowers to: `[Receiver.]$anonymous$(Param,…)Unit`.
fn anonymous_signature(ir: &IrFile, callee: &Callee, parameter: u32) -> String {
    anonymous_signature_of(declared_function_type(ir, callee, parameter))
}

/// The `signatureString` of the anonymous function a lambda of the declared function type
/// `declared` lowers to.
pub(super) fn anonymous_signature_of(declared: Option<Ty>) -> String {
    let (receiver, parameters) = match declared.as_ref().map(|ty| ty.kind()) {
        Some(TyKind::Fun(signature)) => {
            let (receiver, rest) = match signature.params.split_first() {
                Some((first, rest)) if signature.has_receiver => (Some(*first), rest),
                _ => (None, signature.params.as_slice()),
            };
            (receiver, rest.to_vec())
        }
        _ => (None, Vec::new()),
    };
    format!(
        "{}$anonymous$({})Unit",
        receiver.map_or(String::new(), |receiver| format!(
            "{}.",
            simple_type_name(receiver)
        )),
        parameters
            .into_iter()
            .map(simple_type_name)
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// Whether parameter `parameter` of the function `callee` selects is a `@Composable () -> Unit`, in
/// the file or in a library the Compose compiler plugin compiled.
pub(super) fn composable_lambda_parameter(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    callee: &Callee,
    parameter: u32,
    composable: TypeName,
) -> bool {
    if let Some(function) = callee.source_function() {
        return composable_arity(ir, function, parameter as usize, composable).is_some();
    }
    let Callee::External { target, params, .. } = callee else {
        return false;
    };
    let Some(shape) = source.checked.dependency_shape(*target) else {
        return false;
    };
    shape.composable_parameters.get(parameter as usize) == Some(&true)
        && params.get(parameter as usize).is_some_and(|ty| {
            matches!(
                ty.kind(),
                TyKind::Fun(signature)
                    if matches!(signature.ret.kind(), TyKind::Unit)
                        && signature.params.len() < SLOTS_PER_INT
                        && signature.context_count == 0
                        && !signature.suspend
            )
        })
}

/// Each argument a call supplies, with the callee parameter it is passed to; the parameters it
/// omits take their defaults.
pub(super) fn supplied_arguments<'a>(
    callee: &'a Callee,
    args: &'a [ExprId],
) -> impl Iterator<Item = (u32, ExprId)> + 'a {
    let omitted = omitted_parameters(callee);
    (0u32..)
        .filter(move |parameter| !omitted.contains(parameter))
        .zip(args.iter().copied())
}

/// The parameters whose arguments a call omits.
pub(super) fn omitted_parameters(callee: &Callee) -> &[u32] {
    match callee {
        Callee::LocalWithDefaults { defaults, .. } => defaults,
        Callee::External { defaults, .. } => defaults,
        _ => &[],
    }
}
