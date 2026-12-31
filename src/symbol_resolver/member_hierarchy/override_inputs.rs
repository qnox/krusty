//! The inputs an override slot compares, as each provider publishes them.

use crate::libraries::FunctionInfo;
use crate::types::{Ty, TyKind};

/// The inputs of an inherited declaration as an override slot sees them: its receiver-specialized
/// inputs, with the Java flexibility of a type variable written as a classifier argument retained.
/// kotlinc matches `Class<out File?>` against `Class<? extends T>` with `T = File` because the
/// inherited argument is `File!`. The specialized inputs stay the single source of the slot; the
/// declared inputs only say where a flexible variable stood.
pub(crate) fn inherited_override_inputs(inherited: &FunctionInfo) -> std::borrow::Cow<'_, [Ty]> {
    let specialized = with_plain_vararg_array(inherited, inherited.semantic_params());
    match inherited.source_inputs.as_deref() {
        Some(declaration) if declaration.signature.params.len() == specialized.len() => {
            std::borrow::Cow::Owned(
                declaration
                    .signature
                    .params
                    .iter()
                    .zip(specialized.iter())
                    .map(|(&declared, &specialized)| flexible_input(declared, specialized))
                    .collect(),
            )
        }
        _ => specialized,
    }
}

/// One inherited input with its Java flexibility. A `T!` input bound to the implementing
/// declaration's own type parameter is still flexible, so `T & Any` overrides it too.
fn flexible_input(declared: Ty, specialized: Ty) -> Ty {
    if declared.is_platform_nullable() && specialized.is_ty_param() {
        return Ty::platform_nullable(specialized);
    }
    crate::symbol_resolver::member_specialization::retain_flexible_type_arguments(
        declared,
        specialized,
        crate::symbol_resolver::member_specialization::BoundTypeParameters::Rigid,
    )
}

/// A `vararg x: T` parameter is an `Array<out T>` inside its declaration whichever provider
/// published it. Kotlin metadata spells that array with its `out` projection and a source
/// parameter as the plain `Array<T>` its callers pack, so the override slot reads every vararg
/// parameter as the plain array: a source `vararg` overrides a library's.
pub(super) fn with_plain_vararg_array<'a>(
    function: &FunctionInfo,
    params: std::borrow::Cow<'a, [Ty]>,
) -> std::borrow::Cow<'a, [Ty]> {
    if !function.call_sig.vararg {
        return params;
    }
    let slot = function
        .call_sig
        .vararg_index
        .unwrap_or_else(|| params.len().saturating_sub(1));
    let Some(&declared) = params.get(slot) else {
        return params;
    };
    let TyKind::Obj(owner, arguments) = declared.kind() else {
        return params;
    };
    let [element] = arguments.as_slice() else {
        return params;
    };
    let TyKind::OutProjection(plain) = element.kind() else {
        return params;
    };
    let mut owned = params.into_owned();
    owned[slot] = Ty::obj_args_name(owner, &[plain]);
    std::borrow::Cow::Owned(owned)
}
