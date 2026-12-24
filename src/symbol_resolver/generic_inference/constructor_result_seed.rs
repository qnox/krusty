//! Seeding a constructor's result variables from the expected type of the construction.

use super::*;
use crate::types::TyKind;

/// Seed every unbound constructor formal from an expected applied supertype, or none of them.
pub(crate) fn seed_unbound_constructor_result_from_symbols<S: AsRef<str>>(
    source: &dyn SymbolSource,
    owner: TypeName,
    type_params: &[S],
    type_param_bounds: &[Vec<Ty>],
    expected: Option<Ty>,
    bindings: &mut GSigBinds,
) {
    let Some(expected) = expected.filter(|expected| *expected != Ty::Error) else {
        return;
    };
    let type_params = &crate::types::TyParamName::all(type_params);
    // The expected type may name the constructed classifier directly while carrying type
    // variables owned by the enclosing declaration. Generic return inference deliberately avoids
    // treating same-shaped symbolic identities as ordinary lower-bound evidence, but constructor
    // result inference crosses declaration ownership and must retain them exactly. Use the direct
    // classifier constraint first, committing it only when it completes every still-unbound slot;
    // the hierarchy walk below remains responsible for expected supertypes.
    let mut direct = bindings.clone();
    constrain_constructor_result(owner, type_params, Some(expected), &mut direct);
    crate::trace_compiler!(
        "expected_call",
        "constructor result seed owner={owner:?} formals={type_params:?} expected={expected:?} existing={bindings:?} direct={direct:?}",
    );
    // A star projection in the expected type (`Req<*, String>`) says nothing about its slot, which
    // the arguments still infer; every other slot must be completed by the expected application.
    let star_slots = match expected.non_null().kind() {
        TyKind::Obj(expected_owner, expected_args) if expected_owner == owner => expected_args
            .iter()
            .map(|argument| argument.is_star_projection())
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    if type_params.iter().enumerate().all(|(index, formal)| {
        direct.contains_key(formal.as_str()) || star_slots.get(index).copied().unwrap_or(false)
    }) {
        for formal in type_params {
            if let Some(&seed) = direct.get(formal.as_str()) {
                bindings.entry(*formal).or_insert(seed);
            }
        }
        return;
    }
    let symbolic_arguments = type_params
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let bound = type_param_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            Ty::ty_param(name, bound)
        })
        .collect::<Vec<_>>();
    let signature = GenericSig {
        formals: crate::types::TyParamName::all(type_params),
        formal_bounds: type_param_bounds.to_vec(),
        receiver: None,
        params: Vec::new(),
        ret: Ty::obj_args_name(owner, &symbolic_arguments),
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    };
    // Ordinary unification deliberately does not bind one declaration's inference variable to a
    // different declaration's still-symbolic variable: argument inference must remain free to find
    // concrete evidence later. An expected constructor result is different—it is a fixed contextual
    // constraint, and its applied supertype may carry exactly such an enclosing variable
    // (`Yield<T> : Values<T>` expected as `Values<TItem>`). Project the constructed type to the
    // expected owner, then preserve those cross-declaration identities before checking the ordinary
    // concrete-return path below.
    if let Some(projected) = return_shape_at_expected_owner(source, signature.ret, expected) {
        let symbolic = infer_generic_symbolic_return_constraints(
            source,
            projected,
            expected,
            &signature.formals,
        );
        crate::trace_compiler!(
            "expected_call",
            "constructor symbolic result owner={owner:?} projected={projected:?} expected={expected:?} bindings={:?} constrained={:?} conflicts={:?}",
            symbolic.bindings,
            symbolic.constrained_formals,
            symbolic.conflicting_formals,
        );
        if symbolic.conflicting_formals.is_empty() {
            let mut trial = bindings.clone();
            for (formal, seed) in symbolic.bindings {
                trial.entry(formal).or_insert(seed);
            }
            let complete = type_params
                .iter()
                .all(|formal| trial.contains_key(formal.as_str()));
            let valid = complete
                && generic_bindings_satisfy_bounds(&signature, &trial, |actual, bound| {
                    let mut actual = actual.projection_inner().unwrap_or(actual);
                    let mut seen = crate::fx_hash::HashSet::default();
                    while let TyKind::TyParam(name, upper) | TyKind::Var(name, upper) =
                        actual.kind()
                    {
                        if !seen.insert(name) {
                            break;
                        }
                        actual = upper.projection_inner().unwrap_or(upper);
                    }
                    crate::assignable::is_assignable(
                        &crate::assignable::TyCtx::new(),
                        &SourceOracle(source),
                        actual,
                        bound,
                    )
                });
            crate::trace_compiler!(
                "expected_call",
                "constructor symbolic trial={trial:?} bounds={:?} complete={complete} valid={valid}",
                signature.formal_bounds,
            );
            if valid {
                *bindings = trial;
                return;
            }
        }
    }
    let Some(seeds) = infer_generic_return_bindings_from_symbols(
        source,
        &signature,
        expected,
        |actual, bound| {
            crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &SourceOracle(source),
                actual,
                bound,
            )
        },
    ) else {
        return;
    };
    if !type_params
        .iter()
        .all(|formal| bindings.contains_key(formal.as_str()) || seeds.contains_key(formal.as_str()))
    {
        return;
    }
    for formal in type_params {
        if let Some(&seed) = seeds.get(formal.as_str()) {
            bindings
                .entry(crate::types::TyParamName::new(formal))
                .or_insert(seed);
        }
    }
}
