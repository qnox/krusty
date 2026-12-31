//! Expected-result bounds and equalities merged into generic call substitutions.

use super::{
    formal_has_unprojected_expected_occurrence, formal_variance_in_type,
    generic_bindings_satisfy_bounds, matched_result_shapes, GSigBinds, GenericSig, SymbolSource,
    Ty,
};
use crate::types::TyKind;

/// Commit the equality `formal = fixed` that an expected result imposes, replacing whatever
/// argument evidence bound `formal` before. The equality is accepted only when the complete
/// substitution still satisfies every declared bound (`bound_admits`) and every argument the
/// caller checks (`arguments_admit`, given the substitution): argument evidence is a bound on the
/// variable, not its value, but a value the arguments cannot take is no solution. Ordinary calls
/// and constructors share this commitment; each supplies only how its own arguments are admitted.
pub(crate) fn commit_expected_result_equality(
    signature: &GenericSig,
    bindings: &mut GSigBinds,
    formal: crate::types::TyParamName,
    fixed: Ty,
    bound_admits: impl FnMut(Ty, Ty) -> bool,
    arguments_admit: impl FnOnce(&GSigBinds) -> bool,
) -> bool {
    let mut trial = bindings.clone();
    trial.insert(formal, fixed);
    if !generic_bindings_satisfy_bounds(signature, &trial, bound_admits) || !arguments_admit(&trial)
    {
        return false;
    }
    *bindings = trial;
    true
}

/// Type variables fixed by an expected-result equality.
///
/// An invariant return constructor imposes the ordinary equality. A provider-flexible variable at
/// a nested covariant result position also takes the fixed expected face: `Box<T!>` expected as
/// `Box<String>` fixes `T` to `String`. A contravariant occurrence remains a lower bound, while a
/// root `T!` is deliberately excluded; nullable value arguments own that root collapse and must
/// remain rejected by a non-null expected result.
pub(crate) fn expected_result_equality_formals(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
    expected_bindings: &GSigBinds,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    let Some((declared, expected)) = matched_result_shapes(source, signature.ret, expected) else {
        return crate::fx_hash::HashSet::default();
    };
    signature
        .formals
        .iter()
        .filter(|formal| {
            expected_bindings.get((*formal).as_str()).is_some()
                && formal_has_unprojected_expected_occurrence(declared, expected, formal)
                && match formal_variance_in_type(source, declared, formal) {
                    Some(crate::types::TypeVariance::Invariant) => true,
                    Some(crate::types::TypeVariance::Out) => {
                        formal_has_nested_flexible_expected_occurrence(declared, expected, formal)
                    }
                    Some(crate::types::TypeVariance::In) | None => false,
                }
        })
        .cloned()
        .collect()
}

/// Whether `formal` occurs under a provider-flexible wrapper below the result root and the paired
/// expected occurrence rejects null. Outer nullability wrappers do not make an occurrence nested;
/// only entering an object/function component does.
fn formal_has_nested_flexible_expected_occurrence(
    declared: Ty,
    expected: Ty,
    formal: &str,
) -> bool {
    fn visit(declared: Ty, expected: Ty, formal: &str, nested: bool) -> bool {
        match declared.kind() {
            TyKind::PlatformNullable(inner) => {
                if nested
                    && matches!(inner.kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal)
                    && !expected.admits_null()
                {
                    return true;
                }
                visit(inner, expected.non_null(), formal, nested)
            }
            TyKind::Nullable(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::MutabilityFlexible(inner) => {
                visit(inner, expected.non_null(), formal, nested)
            }
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => visit(
                inner,
                expected.projection_inner().unwrap_or(expected),
                formal,
                nested,
            ),
            TyKind::StarProjection(_) => false,
            TyKind::Obj(declared_owner, declared_arguments) => {
                let TyKind::Obj(expected_owner, expected_arguments) = expected.non_null().kind()
                else {
                    return false;
                };
                declared_owner == expected_owner
                    && declared_arguments.len() == expected_arguments.len()
                    && declared_arguments
                        .iter()
                        .copied()
                        .zip(expected_arguments.iter().copied())
                        .any(|(declared, expected)| visit(declared, expected, formal, true))
            }
            TyKind::Fun(declared) => {
                let TyKind::Fun(expected) = expected.non_null().kind() else {
                    return false;
                };
                declared.params.len() == expected.params.len()
                    && declared.context_count == expected.context_count
                    && declared.has_receiver == expected.has_receiver
                    && declared.suspend == expected.suspend
                    && (declared
                        .params
                        .iter()
                        .copied()
                        .zip(expected.params.iter().copied())
                        .any(|(declared, expected)| visit(declared, expected, formal, true))
                        || visit(declared.ret, expected.ret, formal, true))
            }
            _ => false,
        }
    }

    visit(declared, expected, formal, false)
}

/// The parts of a callable or constructor that decide which of its variables only a lambda's
/// result evidences.
pub(crate) struct LambdaResultShape<'a> {
    pub(crate) formals: &'a [crate::types::TyParamName],
    pub(crate) receiver: Option<Ty>,
    pub(crate) params: &'a [Ty],
    pub(crate) ret: Ty,
}

/// Type variables whose only evidence is a lambda argument's result, and that the expected result
/// bounds only from above (a covariant position of the result).
///
/// The expected type is an upper constraint there, not the variable's value: the lambda's own
/// result is the lower constraint that solves it (`Res.Available { Sub() }` expected as
/// `Res<Base>` is `Res<Sub>`). A variable a lambda reads as an input, or that another parameter
/// mentions, still takes the expected type, which nothing else can supply first.
pub(crate) fn lambda_result_formals_of(
    source: &dyn SymbolSource,
    shape: LambdaResultShape<'_>,
    expected: Ty,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    // The expectation constrains the result at the expected owner: a constructed `Available<T>`
    // is invariant in `T`, but its supertype `Res<out T>` is what the context asks for.
    let Some((declared, _)) = matched_result_shapes(source, shape.ret, expected.written_face())
    else {
        return crate::fx_hash::HashSet::default();
    };
    shape
        .formals
        .iter()
        .filter(|formal| {
            let formal = formal.as_str();
            let names = [formal.to_string()];
            formal_variance_in_type(source, declared, formal)
                == Some(crate::types::TypeVariance::Out)
                && shape
                    .receiver
                    .is_none_or(|receiver| !crate::types::ty_mentions_param(receiver, &names))
                && shape
                    .params
                    .iter()
                    .all(|parameter| match parameter.non_null().kind() {
                        TyKind::Fun(function) => !function
                            .params
                            .iter()
                            .any(|input| crate::types::ty_mentions_param(*input, &names)),
                        _ => !crate::types::ty_mentions_param(*parameter, &names),
                    })
                && shape.params.iter().any(|parameter| {
                    matches!(
                        parameter.non_null().kind(),
                        TyKind::Fun(function)
                            if crate::types::ty_mentions_param(function.ret, &names)
                    )
                })
        })
        .cloned()
        .collect()
}

/// Fill unbound or null-only formal bindings (`Nothing?`) from expected upper bounds when the
/// null-only value is assignable to `upper`. Non-null `Nothing` and proper lower bounds remain.
pub(crate) fn apply_expected_result_upper_bounds(
    formals: &[crate::types::TyParamName],
    explicit_fixes: impl Fn(usize) -> bool,
    bindings: &mut GSigBinds,
    upper_bounds: &GSigBinds,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) {
    for (&formal, &upper) in upper_bounds {
        let Some(index) = formals.iter().position(|declared| *declared == formal) else {
            continue;
        };
        if explicit_fixes(index) || upper.mentions_error() || upper.mentions_pending() {
            continue;
        }
        let replace = bindings.get(&formal).copied().is_none_or(|current| {
            super::null_only(current) && admits(super::inference_actual(current), upper)
        });
        if replace {
            bindings.insert(formal, upper);
        }
    }
}
