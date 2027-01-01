//! The slots through which a lifted lambda's own parameters arrive. A generic `FunctionN.invoke`
//! or SAM slot carries a value class boxed; a typed lambda-class `invoke` takes its carrier.

use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrFile};
use krusty::types::{Ty, TyKind, TypeName};
use krusty::value_classes::UnderlyingTypes as Under;

/// The suspend lambdas that become `SuspendLambda` classes: each one a plain function value with a
/// class site, not SAM converted and not an argument an inline call's splice consumes. kotlinc
/// writes every suspend lambda so; the others are realized another way here, over the lifted
/// function, and keep the boxed slot that realization hands them.
pub(super) fn suspend_lambda_classes(ir: &IrFile, suspend_fids: &HashSet<u32>) -> HashSet<u32> {
    suspend_fids
        .iter()
        .copied()
        .filter(|fid| {
            ir.lambda_own_params_from.contains_key(fid)
                && !ir.lambda_sam_signature.contains_key(fid)
                && crate::lambda_classes::site(ir, *fid).is_some()
        })
        .collect()
}

/// Where a lifted lambda's own parameters begin when they arrive through a generic `FunctionN` or
/// SAM slot, which carries a value class boxed. A suspend lambda that becomes a `SuspendLambda`
/// class has no such slot: kotlinc's typed `invoke-<hash>` takes each value class as its carrier,
/// the erased `FunctionN.invoke` bridge unboxing the box it receives, so its implementation takes
/// the carrier like any other function.
pub(super) fn boxed_lambda_own_params_from(
    own_params_from: &HashMap<u32, u32>,
    suspend_lambda_classes: &HashSet<u32>,
    fid: u32,
) -> Option<u32> {
    let own_from = own_params_from.get(&fid).copied()?;
    (!suspend_lambda_classes.contains(&fid)).then_some(own_from)
}

/// Whether a lifted lambda realizes the value class in one of its OWN slots BOXED.
///
/// A plain `FunctionN.invoke` slot is generic (`Object`), and a value class travelling through one is
/// boxed. A SAM conversion targets a DECLARED method instead, so the answer is whatever the interface
/// spells: a slot declared as the value class itself erases to the underlying (kotlinc's
/// `ResultHandler.onResult(Ljava/lang/Object;)` carries the *carrier*, not a `kotlin/Result` box),
/// while a slot declared as a type parameter is generic again and does box. `declared` is the SAM
/// method's declaration at that position; `None` means there is no SAM (or its arity doesn't line up
/// with the lambda's own parameters), which keeps the `FunctionN` reading.
pub(super) fn lambda_slot_is_boxed(declared: Option<&Ty>, value_class: TypeName) -> bool {
    declared.is_none_or(|t| t.non_null().obj_internal() != Some(value_class))
}

/// The SAM method's declared parameter types for a lifted lambda, aligned to the lambda's OWN
/// parameters (`own_from` is where those begin, after the captures). `None` unless the lambda was SAM
/// converted AND the two arities agree — an implicit receiver or context parameter in the lambda's
/// own slots has no counterpart in the interface declaration, and misaligned slots must not be read.
pub(super) fn lambda_sam_params(
    signatures: &HashMap<u32, (Vec<Ty>, Ty)>,
    fid: u32,
    own_from: u32,
    total_params: usize,
) -> Option<&[Ty]> {
    let (params, _) = signatures.get(&fid)?;
    (params.len() == total_params.saturating_sub(own_from as usize)).then_some(params.as_slice())
}

/// Whether a lambda class's `invoke` parameter is a flexible value class (`V!`) over a carrier that
/// cannot hold null, which `invoke` takes as the box, as it does `V?`.
pub(super) fn flexible_boxed_parameter(parameter: &Ty, under: &Under) -> bool {
    matches!(parameter.kind(), TyKind::PlatformNullable(_))
        && parameter
            .non_null()
            .obj_internal()
            .is_some_and(|classifier| {
                under.contains_key(&classifier) && super::nullable_is_boxed(classifier, under)
            })
}

/// The `invoke` functions belonging to lambda classes.
pub(super) fn lambda_class_invokes(ir: &IrFile) -> HashSet<u32> {
    ir.classes
        .iter()
        .filter_map(|class| class.lambda.as_ref().map(|lambda| lambda.invoke))
        .collect()
}

/// The slot type for parameter `index` of function `fid`, boxing own value-class parameters that
/// arrive through a generic or matching boxed SAM slot, and flexible value classes on lambda-class
/// `invoke` implementations.
pub(super) fn parameter_slot_ty(
    fid: u32,
    index: usize,
    param: Ty,
    sam_slot: Option<(u32, Option<&[Ty]>)>,
    lambda_invokes: &HashSet<u32>,
    callable_under: &Under,
    under: &Under,
) -> Ty {
    let boxed_own = sam_slot.is_some_and(|(own_from, sam_params)| {
        index as u32 >= own_from
            && !param.is_nullable()
            && param.non_null().obj_internal().is_some_and(|fq| {
                callable_under.contains_key(&fq)
                    && lambda_slot_is_boxed(
                        sam_params.and_then(|declared| declared.get(index - own_from as usize)),
                        fq,
                    )
            })
    });
    let flexible_boxed = lambda_invokes.contains(&fid) && flexible_boxed_parameter(&param, under);
    if boxed_own {
        Ty::nullable(param)
    } else if flexible_boxed {
        Ty::nullable(param.non_null())
    } else {
        param
    }
}

/// When `fid` is a lambda-class `invoke` whose parameter `param` is a flexible value class over a
/// boxed-nullable carrier, return the nullable value-class slot type it takes; otherwise `None`.
pub(super) fn flexible_boxed_invoke_parameter(
    fid: u32,
    param: Ty,
    lambda_invokes: &HashSet<u32>,
    under: &Under,
) -> Option<Ty> {
    (lambda_invokes.contains(&fid) && flexible_boxed_parameter(&param, under))
        .then(|| Ty::nullable(param.non_null()))
}

/// Whether the lambda `impl_fn` was SAM-converted to a method whose DECLARED return is the very value
/// class the lambda declares — in which case the JVM return is that class's erased underlying and the
/// body's tail already produces it.
pub(super) fn sam_declares_vc_return(
    ir: &IrFile,
    orig_rets: &[Ty],
    impl_fn: u32,
    under: &Under,
) -> bool {
    let Some(x) = orig_rets
        .get(impl_fn as usize)
        .and_then(|t| t.non_null().obj_internal())
        .filter(|fq| under.contains_key(fq))
    else {
        return false;
    };
    ir.lambda_sam_signature
        .get(&impl_fn)
        .is_some_and(|(_, ret)| ret.non_null().obj_internal() == Some(x))
}

/// From 2.5 a lambda class over a flexible value class returns a value-class result of a generic
/// Java interface method as the box, where its bridge would otherwise box the carrier.
pub(super) fn box_flexible_lambda_class_results(
    ir: &mut IrFile,
    orig_rets: &[Ty],
    callable_under: &Under,
    lambda_impls: &mut Vec<(u32, ExprId)>,
) {
    if !ir
        .reference
        .has(krusty::kotlin_version::Quirk::SamLambdaOverFlexibleValueClassIsAClass)
    {
        return;
    }
    let class_results = ir
        .classes
        .iter()
        .filter_map(|class| class.lambda.as_ref())
        .filter(|lambda| {
            lambda
                .bridge
                .param_tys
                .iter()
                .any(|parameter| flexible_boxed_parameter(parameter, callable_under))
                && ir.lambda_sam_signature.contains_key(&lambda.invoke)
                && !sam_declares_vc_return(ir, orig_rets, lambda.invoke, callable_under)
        })
        .map(|lambda| lambda.invoke)
        .collect::<Vec<_>>();
    for invoke in class_results {
        if let Some(body) = ir.functions[invoke as usize].body {
            if !lambda_impls.iter().any(|(function, _)| *function == invoke) {
                lambda_impls.push((invoke, body));
            }
        }
        if let Some(lambda) = ir
            .classes
            .iter_mut()
            .filter_map(|class| class.lambda.as_mut())
            .find(|lambda| lambda.invoke == invoke)
        {
            lambda.bridge.box_ret = None;
        }
    }
}
