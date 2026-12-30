//! Binding a callable's formals from an extension receiver. A formal can occur more than once in
//! the declared receiver; each occurrence is one constraint at the variance the receiver reads it
//! at, so a formal every occurrence reads the same way is solved from all of them, not from the
//! first one the unifier meets.

use super::*;
use crate::types::TypeVariance;

/// Bind each formal a classifier-shaped receiver reads at itself: a member called on `this` inside
/// its own generic class has the receiver `Box<T>` for the declared `Box<T>`, and the unifier
/// records no `T = T` (an unconstrained formal is absence of evidence there). The receiver fixes
/// the class's own parameter, so a value argument must not reopen it. Only a parameter the
/// receiver's classifier declares is such a formal: another declaration's parameter that a
/// substituted receiver merely names (`it: Option<T>` inside `fun <T> ...`) is that declaration's.
pub(crate) fn fix_receiver_identity_arguments(
    source: &dyn SymbolSource,
    declared: Ty,
    receiver: Ty,
    bindings: &mut GSigBinds,
) {
    let (TyKind::Obj(owner, declared_arguments), TyKind::Obj(_, receiver_arguments)) =
        (declared.non_null().kind(), receiver.non_null().kind())
    else {
        return;
    };
    let owner_formals = source
        .classifier(owner)
        .map(|classifier| classifier.type_params.clone())
        .unwrap_or_default();
    for (&declared, &receiver) in declared_arguments.iter().zip(receiver_arguments.iter()) {
        match (declared.kind(), receiver.kind()) {
            (
                TyKind::TyParam(name, _) | TyKind::Var(name, _),
                TyKind::TyParam(actual, _) | TyKind::Var(actual, _),
            ) if name == actual => {
                if owner_formals
                    .iter()
                    .any(|formal| formal.as_str() == name.as_str())
                {
                    bindings.entry(name).or_insert(receiver);
                }
            }
            _ => fix_receiver_identity_arguments(source, declared, receiver, bindings),
        }
    }
}

/// Unify `declared` with the call's `receiver` into `bindings`, then solve each formal that the
/// receiver reaches more than once and only covariantly or only contravariantly from all of its
/// occurrences: `Duo<T, T>` (both `out`) on a `Duo<A, B>` joins its lower bounds at their common
/// supertype, and `Inputs<T, T>` (both `in`) on an `Inputs<Any, String>` meets its upper bounds at
/// `String`. A formal already bound before the receiver (an explicit type argument) keeps its
/// binding, and one with an invariant occurrence keeps the unifier's equality.
pub(crate) fn unify_receiver_from_symbols(
    source: &dyn SymbolSource,
    declared: Ty,
    receiver: Ty,
    bindings: &mut GSigBinds,
) {
    // A value proved to be several types is each of them, so every constituent constrains the
    // formals of a classifier-shaped declared receiver (`Holder<T>` reached through one of them).
    // A bare formal receiver (`<T> T.also`) is the whole value: it binds to the intersection,
    // nullability included, as any other receiver binds a bare formal.
    if let (true, TyKind::Intersection(parts)) =
        (is_classifier_shaped(declared), receiver.non_null().kind())
    {
        for &part in parts.iter() {
            unify_receiver_from_symbols(source, declared, part, bindings);
        }
        return;
    }
    let bound_before = bindings.keys().copied().collect::<Vec<_>>();
    unify_ty_from_symbols(source, declared, receiver, bindings);
    let mut occurrences = Vec::new();
    receiver_occurrence_constraints(
        source,
        declared,
        receiver,
        TypeVariance::Out,
        &mut occurrences,
    );
    let mut formals = Vec::<&String>::new();
    for (formal, _, _) in &occurrences {
        if !formals.contains(&formal) && !bound_before.iter().any(|bound| **bound == **formal) {
            formals.push(formal);
        }
    }
    let mut solved = GSigBinds::default();
    for formal in formals {
        let constraints = occurrences
            .iter()
            .filter(|(occurrence, _, _)| occurrence == formal)
            .collect::<Vec<_>>();
        if constraints.len() < 2 {
            continue;
        }
        let types = constraints.iter().map(|(_, _, ty)| *ty).collect::<Vec<_>>();
        let reads = |variance| constraints.iter().all(|(_, read, _)| *read == variance);
        let solution = if reads(TypeVariance::Out) {
            merge_inferred_lower_bounds_from_symbols(source, &types)
        } else if reads(TypeVariance::In) {
            greatest_lower_bound(source, &types)
        } else {
            continue;
        };
        solved.insert(formal.into(), solution);
    }
    bindings.extend(solved);
}

/// Whether `ty` is a classifier application, possibly nullable, rather than a bare formal.
fn is_classifier_shaped(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Obj(..) => true,
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner) => is_classifier_shaped(inner),
        _ => false,
    }
}

/// Collect one constraint per type-parameter occurrence in a declared receiver: the type the actual
/// receiver supplies at that position and the variance the receiver reads it at, from use-site
/// projections and declaration-site variance. An actual receiver of a subclass is read through its
/// applied supertype of the declared classifier.
fn receiver_occurrence_constraints(
    source: &dyn SymbolSource,
    declared: Ty,
    actual: Ty,
    variance: TypeVariance,
    out: &mut Vec<(String, TypeVariance, Ty)>,
) {
    match declared.non_null().kind() {
        TyKind::TyParam(name, _) => {
            let mut solution = GSigBinds::default();
            unify_ty_from_symbols(source, declared, actual, &mut solution);
            if let Some(&ty) = solution.get(name.as_str()) {
                out.push((name.to_string(), variance, ty));
            }
        }
        TyKind::Obj(owner, declared_args) if !declared_args.is_empty() => {
            let oracle = SourceOracle(source);
            let Some(applied) = crate::assignable::applied_supertype(
                &oracle,
                actual.non_null(),
                Ty::obj_name(owner),
            ) else {
                return;
            };
            let classifier = source.classifier(owner);
            for (index, (&declared_arg, &actual_arg)) in
                declared_args.iter().zip(applied.type_args()).enumerate()
            {
                let (declared_arg, own) = match declared_arg.kind() {
                    TyKind::InProjection(inner) => (inner, TypeVariance::In),
                    TyKind::OutProjection(inner) => (inner, TypeVariance::Out),
                    TyKind::StarProjection(_) => continue,
                    _ => (
                        declared_arg,
                        classifier
                            .as_ref()
                            .and_then(|classifier| {
                                classifier.type_param_variances.get(index).copied()
                            })
                            .unwrap_or(TypeVariance::Invariant),
                    ),
                };
                if matches!(actual_arg.kind(), TyKind::StarProjection(_)) {
                    continue;
                }
                let actual_arg = actual_arg.projection_inner().unwrap_or(actual_arg);
                receiver_occurrence_constraints(
                    source,
                    declared_arg,
                    actual_arg,
                    compose(variance, own),
                    out,
                );
            }
        }
        // A function type reads its receiver, context and value parameters contravariantly and
        // its result covariantly. A nominal functional actual is read through its function shape.
        TyKind::Fun(declared_shape) => {
            let actual = actual.non_null();
            let actual = if actual.is_fun() {
                actual
            } else {
                match crate::symbol_resolver::classifier_callable_signature(source, actual) {
                    Some(shape) => shape,
                    None => return,
                }
            };
            let TyKind::Fun(actual_shape) = actual.kind() else {
                return;
            };
            // The semantic function relation compares the flattened receiver, context and value
            // parameters, so `String.() -> R` and `(String) -> R` values are interchangeable; only
            // a `suspend` value never reaches a regular function type.
            if declared_shape.params.len() != actual_shape.params.len()
                || (actual_shape.suspend && !declared_shape.suspend)
            {
                return;
            }
            for (&declared_param, &actual_param) in
                declared_shape.params.iter().zip(&actual_shape.params)
            {
                receiver_occurrence_constraints(
                    source,
                    declared_param,
                    actual_param,
                    compose(variance, TypeVariance::In),
                    out,
                );
            }
            receiver_occurrence_constraints(
                source,
                declared_shape.ret,
                actual_shape.ret,
                compose(variance, TypeVariance::Out),
                out,
            );
        }
        _ => {}
    }
}

/// The variance at which a position read at `outer` reads a nested position it reads at `inner`.
fn compose(outer: TypeVariance, inner: TypeVariance) -> TypeVariance {
    match (outer, inner) {
        (TypeVariance::Invariant, _) | (_, TypeVariance::Invariant) => TypeVariance::Invariant,
        (TypeVariance::Out, inner) => inner,
        (TypeVariance::In, TypeVariance::Out) => TypeVariance::In,
        (TypeVariance::In, TypeVariance::In) => TypeVariance::Out,
    }
}

/// The most general type below every upper constraint: one of them when it is a subtype of all
/// the others, otherwise their intersection.
fn greatest_lower_bound(source: &dyn SymbolSource, upper: &[Ty]) -> Ty {
    upper
        .iter()
        .copied()
        .find(|&candidate| {
            upper
                .iter()
                .all(|&other| resolution_subtype(source, candidate, other))
        })
        .unwrap_or_else(|| {
            let mut parts = Vec::new();
            for &ty in upper {
                if !parts.contains(&ty) {
                    parts.push(ty);
                }
            }
            Ty::intersection(&parts)
        })
}
