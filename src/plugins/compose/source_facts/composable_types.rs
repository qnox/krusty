//! Which declared types are composable function types the transform implements, and the refusal of
//! every other declared type that names one.

use crate::ir::{FunId, IrFile};
use crate::plugins::PluginRejection;
use crate::types::{Ty, TyKind, TypeName};

use super::super::restart_groups::SLOTS_PER_INT;
use super::unsupported;

/// The values the `invoke` of parameter `index` of `function` takes before the composer, the
/// receiver counted, when it is declared a composable function type returning `Unit` and taking
/// fewer than ten values, the composable function types whose calling convention the transform
/// implements: ten or more need a second `$changed` word.
pub(super) fn composable_arity(
    ir: &IrFile,
    function: FunId,
    index: usize,
    composable: TypeName,
) -> Option<u32> {
    // `index` counts the declared value parameters, so an extension receiver ahead of them in the
    // physical parameters is skipped.
    let receiver = usize::from(ir.extension_receiver_fns.contains(&function));
    let &ty = ir.functions[function as usize]
        .params
        .get(index + receiver)?;
    let spelled = ir
        .facts(function)
        .declared_spellings
        .as_ref()
        .and_then(|spellings| spellings.params.get(index))?;
    composable_function_arity(ty, spelled, composable)
}

/// The values the `invoke` of the result of `function` takes before the composer, when its declared
/// return type is a composable function type the transform implements.
pub(super) fn composable_return_arity(
    ir: &IrFile,
    function: FunId,
    composable: TypeName,
) -> Option<u32> {
    let spelled = ir
        .facts(function)
        .declared_spellings
        .as_ref()
        .map(|spellings| &spellings.ret)?;
    composable_function_arity(ir.functions[function as usize].ret, spelled, composable)
}

/// The values the `invoke` of a value of type `ty`, spelled `spelled`, takes before the composer,
/// when it is a composable function type returning `Unit` that the transform implements.
fn composable_function_arity(
    ty: Ty,
    spelled: &crate::ir::Spelled,
    composable: TypeName,
) -> Option<u32> {
    let TyKind::Fun(signature) = ty.kind() else {
        return None;
    };
    (matches!(signature.ret.kind(), TyKind::Unit)
        && signature.context_count == 0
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
    .then_some(signature.params.len() as u32)
}

/// Reject every declared type that names a composable function type, except the parameters
/// `admitted` names, whose calling convention the transform implements.
pub(super) fn reject_composable_types(
    ir: &IrFile,
    composable: TypeName,
    admitted: impl Fn(FunId, usize) -> bool,
    admitted_return: impl Fn(FunId) -> bool,
    rejections: &mut Vec<PluginRejection>,
) {
    let names_composable = |spelled: &crate::ir::Spelled| spelled_mentions(spelled, composable);
    let functions = ir
        .declared_spelling_functions()
        .filter(|&(function, spellings)| {
            (names_composable(&spellings.ret) && !admitted_return(function))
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
