//! How the results of two declarations in one member family compare.

use super::function_input_shapes_match;
use crate::libraries::{FunctionInfo, GenericSig};
use crate::symbol_resolver::resolution_subtype;
use crate::symbol_source::SymbolSource;
use crate::types::Ty;
use std::cmp::Ordering;

/// Whether `implementation` has a result that may override `inherited`'s result. Input-slot
/// equivalence and result covariance are separate semantic facts: a provider-normalized input key
/// must never by itself discharge a declaration with a narrower result.
pub(crate) fn function_result_refines(
    source: &dyn SymbolSource,
    implementation: &FunctionInfo,
    inherited: &FunctionInfo,
) -> bool {
    checked_function_result_refines(
        source,
        (
            implementation,
            implementation.ret.apply(implementation.callable.ret),
        ),
        (inherited, inherited.ret.apply(inherited.callable.ret)),
    )
}

/// [`function_result_refines`] over the results each side supplies: a checked body's result
/// rather than its published header, and an inherited result as its call site publishes it.
pub(crate) fn checked_function_result_refines(
    source: &dyn SymbolSource,
    (implementation, result): (&FunctionInfo, Ty),
    (inherited, inherited_result): (&FunctionInfo, Ty),
) -> bool {
    applied_result_refines(
        source,
        (implementation.generic_sig.as_ref(), result),
        (inherited.generic_sig.as_ref(), inherited_result),
    )
}

/// As [`checked_function_result_refines`], for a declaration known by its applied signature.
pub(crate) fn applied_result_refines(
    source: &dyn SymbolSource,
    (implementation, result): (Option<&GenericSig>, Ty),
    (inherited, inherited_result): (Option<&GenericSig>, Ty),
) -> bool {
    let result = if source.precise_flexible_lower_constraint() {
        result.platform_lower_bound()
    } else {
        result
    };
    resolution_subtype(
        source,
        normalized_function_result(implementation, result),
        normalized_function_result(inherited, inherited_result),
    )
}

/// A result under alpha-normalized declaration variables and their complete declared bounds.
/// Override input matching has already established that the declarations have the same generic
/// shape; result covariance must therefore compare their variables by ordinal, not by source or
/// metadata spelling (`fun <T> f(): T` and `fun <U> f(): U` are the same contract).
fn normalized_function_result(signature: Option<&GenericSig>, result: Ty) -> Ty {
    let Some(signature) = signature else {
        return result;
    };
    let default_bound = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let bounds = signature
        .formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let declared = signature
                .formal_bounds
                .get(index)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let bound = match declared {
                [] => default_bound,
                [bound] => *bound,
                bounds => Ty::intersection(bounds),
            };
            (*formal, bound)
        })
        .collect::<crate::fx_hash::HashMap<_, _>>();
    crate::types::ty_canonicalize_params(
        crate::types::ty_with_transitive_param_bounds(result, &bounds),
        &signature.formals,
    )
}

/// Which of two declarations one receiver inherits side by side types the member they
/// contribute: the one whose declared result strictly refines the other's, whatever their erased
/// faces say (a typed interface member over the same member seen through a raw superclass).
/// `Less` picks `candidate`, `Greater` picks `existing`. `None` leaves the pair to the other
/// override rules, including where a side publishes no declared signature.
pub(super) fn side_by_side_result_order(
    source: &dyn SymbolSource,
    candidate: &FunctionInfo,
    existing: &FunctionInfo,
) -> Option<Ordering> {
    if candidate.receiver_rank != existing.receiver_rank
        || candidate.callable.owner == existing.callable.owner
        || !function_input_shapes_match(source, existing, candidate)
    {
        return None;
    }
    let candidate_result = candidate.generic_sig.as_ref()?.ret;
    let existing_result = existing.generic_sig.as_ref()?.ret;
    let refines = |sub: (&FunctionInfo, Ty), sup: (&FunctionInfo, Ty)| {
        checked_function_result_refines(source, sub, sup)
    };
    match (
        refines((candidate, candidate_result), (existing, existing_result)),
        refines((existing, existing_result), (candidate, candidate_result)),
    ) {
        (true, false) => Some(Ordering::Less),
        (false, true) => Some(Ordering::Greater),
        _ => None,
    }
}
