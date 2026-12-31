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
fn has_receiver(ir: &IrFile, callee: &Callee, parameter: u32) -> bool {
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
