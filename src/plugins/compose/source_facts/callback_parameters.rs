//! Checked composable callback parameter shapes and the source uses they admit.

use crate::fx_hash::HashSet;
use crate::ir::{ExprId, FunId, IrExpr, IrFile};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{FnSig, Ty, TyKind, TypeName};

use super::{unsupported, SLOTS_PER_INT};

/// The argument count for a composable callback the current lambda materializer can create.
pub(super) fn composable_arity(
    ir: &IrFile,
    function: FunId,
    index: usize,
    composable: TypeName,
) -> Option<u32> {
    let signature = declared_composable_callback(ir, function, index, composable)?;
    (signature.ret == Ty::Unit).then_some(signature.params.len() as u32)
}

/// The checked callback signature before Compose adds operands for the composer and change mask.
pub(super) fn declared_composable_callback(
    ir: &IrFile,
    function: FunId,
    index: usize,
    composable: TypeName,
) -> Option<&'static FnSig> {
    // `index` counts the declared value parameters, so an extension receiver ahead of them in the
    // physical parameters is skipped.
    let receiver = usize::from(ir.extension_receiver_fns.contains(&function));
    let &ty = ir.functions[function as usize]
        .params
        .get(index + receiver)?;
    let TyKind::Fun(signature) = ty.kind() else {
        return None;
    };
    let spelled = ir
        .facts(function)
        .declared_spellings
        .as_ref()
        .and_then(|spellings| spellings.params.get(index))?;
    (signature.context_count == 0
        && !signature.suspend
        && signature.params.len() < SLOTS_PER_INT
        && matches!(
            spelled.annotations.as_slice(),
            [crate::ir::TypeUseAnnotation::Checked(checked)] if checked.annotation == composable
        )
        && spelled.expansion_annotations.is_empty()
        && !spelled
            .args
            .iter()
            .any(|argument| spelled_mentions(argument, composable)))
    .then_some(signature)
}

/// A result callback already supplied by the caller uses its own compiled function type. Source
/// arguments need result-aware lambda creation and placement before they can cross this boundary.
pub(super) fn reject_result_callback_arguments(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    composable: TypeName,
    functions: &HashSet<FunId>,
    rejections: &mut Vec<PluginRejection>,
) {
    let result_callback_hosts = ir
        .package_functions
        .iter()
        .filter(|declaration| {
            functions.contains(&declaration.function) && declaration.ret != Ty::Unit
        })
        .filter(|declaration| {
            (0..declaration.params.len()).any(|index| {
                declared_composable_callback(ir, declaration.function, index, composable)
                    .is_some_and(|callback| callback.ret != Ty::Unit)
            })
        })
        .map(|declaration| declaration.function)
        .collect::<HashSet<_>>();
    if result_callback_hosts.is_empty() {
        return;
    }
    for (expression, node) in ir.exprs.iter().enumerate() {
        let IrExpr::Call { callee, .. } = node else {
            continue;
        };
        if callee
            .source_function()
            .is_some_and(|function| result_callback_hosts.contains(&function))
        {
            rejections.push(PluginRejection {
                refusal: true,
                span: source
                    .call_span(ir, expression as ExprId)
                    .unwrap_or(crate::diag::Span::new(0, 0)),
                message: unsupported("a source argument for a composable callback with a result"),
            });
        }
    }
}

/// Reject every declared type that names a composable function type, except the parameters
/// `admitted` names, whose calling convention the transform implements.
pub(super) fn reject_composable_types(
    ir: &IrFile,
    composable: TypeName,
    admitted: impl Fn(FunId, usize) -> bool,
    rejections: &mut Vec<PluginRejection>,
) {
    let names_composable = |spelled: &crate::ir::Spelled| spelled_mentions(spelled, composable);
    let functions = ir
        .declared_spelling_functions()
        .filter(|&(function, spellings)| {
            names_composable(&spellings.ret)
                || names_composable(&spellings.receiver)
                || (0..)
                    .zip(&spellings.params)
                    .any(|(index, spelled)| names_composable(spelled) && !admitted(function, index))
        });
    let properties = ir
        .prop_declared_spellings
        .values()
        .filter(|spellings| {
            names_composable(&spellings.ret)
                || names_composable(&spellings.receiver)
                || spellings.params.iter().any(names_composable)
        })
        .map(|_| "a property");
    let mut names = functions
        .map(|(function, _)| ir.functions[function as usize].name.as_str())
        .chain(properties)
        .map(str::to_string)
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    rejections.extend(names.into_iter().map(|name| PluginRejection {
        refusal: true,
        span: crate::diag::Span::new(0, 0),
        message: unsupported(&format!("the composable function type in `{name}`")),
    }));
}

fn spelled_mentions(spelled: &crate::ir::Spelled, annotation: TypeName) -> bool {
    spelled
        .annotations
        .iter()
        .chain(&spelled.expansion_annotations)
        .any(|applied| matches!(applied, crate::ir::TypeUseAnnotation::Checked(checked) if checked.annotation == annotation))
        || spelled
            .args
            .iter()
            .chain(spelled.alias_args.iter().map(|(_, spelled)| spelled))
            .any(|argument| spelled_mentions(argument, annotation))
}
