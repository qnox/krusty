//! Checked composable callback parameter shapes and the source uses they admit.

use crate::fx_hash::HashSet;
use crate::ir::{Callee, ExprId, IrExpr, IrFile};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{Ty, TyKind, TypeName};

use super::composable_types::declared_composable_callback;
use super::{
    simple_type_name, supplied_arguments, unsupported, ComposableLambda, Memoization, SLOTS_PER_INT,
};

/// Only operands with recorded result-lambda materialization can cross the physical ABI.
pub(super) fn reject_result_callback_arguments(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    composable: TypeName,
    materialized: &[ComposableLambda],
    rejections: &mut Vec<PluginRejection>,
) {
    let materialized = materialized
        .iter()
        .filter(|lambda| lambda.memoization == Memoization::DirectResult)
        .flat_map(|lambda| match &lambda.site {
            super::LambdaSite::Argument(call) => vec![(*call, lambda.lambda)],
            super::LambdaSite::Returned(_) => Vec::new(),
            super::LambdaSite::Binding(binding) => binding.forwarded.clone(),
        })
        .collect::<HashSet<_>>();
    // Inline templates have their own expression identities. The actual callable body is checked
    // against its exact proven use edges. Defaults can also be emitted later by either backend.
    let mut roots = crate::ir::emitted_body_roots(ir);
    for (function, _) in ir.functions.iter().enumerate() {
        if let Some(defaults) = ir.param_defaults(function as crate::ir::FunId) {
            roots.extend(defaults.iter().flatten().copied());
        }
    }
    roots.extend(ir.class_ctor_default_roots());
    let live = roots
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .collect::<HashSet<_>>();
    for (expression, node) in ir.exprs.iter().enumerate() {
        let IrExpr::Call { callee, args, .. } = node else {
            continue;
        };
        let call = expression as ExprId;
        if live.contains(&call)
            && supplied_arguments(callee, args).any(|(parameter, value)| {
                !materialized.contains(&(call, value))
                    && callback_result(ir, source, callee, parameter, composable)
                        .is_some_and(|result| result != Ty::Unit)
            })
        {
            rejections.push(PluginRejection {
                refusal: true,
                span: source
                    .call_span(ir, call)
                    .unwrap_or(crate::diag::Span::new(0, 0)),
                message: unsupported("a source argument for a composable callback with a result"),
            });
        }
    }
}
/// The function type parameter `parameter` of `callee` declares.
pub(super) fn declared_function_type(ir: &IrFile, callee: &Callee, parameter: u32) -> Option<Ty> {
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
/// `parameter` of `callee` lowers to: `[Receiver.]$anonymous$(Param,…)Result`.
pub(super) fn anonymous_signature(ir: &IrFile, callee: &Callee, parameter: u32) -> String {
    anonymous_signature_of(declared_function_type(ir, callee, parameter))
}

/// The `signatureString` of the anonymous function a lambda of the declared function type
/// `declared` lowers to.
pub(super) fn anonymous_signature_of(declared: Option<Ty>) -> String {
    let (receiver, parameters, result) = match declared.as_ref().map(|ty| ty.kind()) {
        Some(TyKind::Fun(signature)) => {
            let (receiver, rest) = match signature.params.split_first() {
                Some((first, rest)) if signature.has_receiver => (Some(*first), rest),
                _ => (None, signature.params.as_slice()),
            };
            (receiver, rest.to_vec(), signature.ret)
        }
        _ => (None, Vec::new(), Ty::Unit),
    };
    format!(
        "{}$anonymous$({}){}",
        receiver.map_or(String::new(), |receiver| format!(
            "{}.",
            simple_type_name(receiver)
        )),
        parameters
            .into_iter()
            .map(simple_type_name)
            .collect::<Vec<_>>()
            .join(","),
        simple_type_name(result),
    )
}

/// Whether this selected parameter receives a materialized composable lambda.
pub(super) fn composable_lambda_parameter(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    callee: &Callee,
    parameter: u32,
    composable: TypeName,
) -> bool {
    callback_result(ir, source, callee, parameter, composable).is_some()
}

pub(super) fn callback_result(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    callee: &Callee,
    parameter: u32,
    composable: TypeName,
) -> Option<Ty> {
    if let Some(function) = callee.source_function() {
        let callback = declared_composable_callback(ir, function, parameter as usize, composable)?;
        let traced = ir.functions[function as usize].ret != Ty::Unit
            && ir
                .function_annotations
                .get(&function)
                .is_some_and(|annotations| {
                    annotations
                        .applications()
                        .any(|annotation| annotation.internal == composable)
                });
        return (callback.ret == Ty::Unit || traced).then_some(callback.ret);
    }
    let Callee::External { target, params, .. } = callee else {
        return None;
    };
    let shape = source.checked.dependency_shape(*target)?;
    let TyKind::Fun(signature) = params.get(parameter as usize)?.kind() else {
        return None;
    };
    (shape.composable_parameters.get(parameter as usize) == Some(&true)
        && signature.params.len() < SLOTS_PER_INT
        && signature.context_count == 0
        && !signature.suspend)
        .then_some(signature.ret)
}
