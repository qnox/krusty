//! Which formals of a call's result the expected type constrains, and how: an occurrence paired
//! with a use-site projection (`in`, `out`, `*`) only bounds the formal, while an unprojected one
//! states it.

use super::*;

/// Result formals whose matching expected occurrence is not a use-site projection. These may be
/// used to contextualize a postponed nested producer before its argument constraint is materialized;
/// a star/`in`/`out` expectation remains only an upper/lower bound and must not become an equality.
pub(crate) fn unprojected_expected_result_formals(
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
        })
        .cloned()
        .collect()
}

/// Whether at least one occurrence of `formal` in the declared result is paired with an
/// unprojected expected type. Inference bindings have already stripped use-site projections, so
/// inspecting the bound value cannot distinguish invariant `Box<Any?>` from `Box<out Any?>`.
pub(super) fn formal_has_unprojected_expected_occurrence(
    declared: Ty,
    expected: Ty,
    formal: &str,
) -> bool {
    // An occurrence under a projection is only bounded by it (`List<T>` against `out List<String>`
    // is `T <: String`), never equal to the expected argument.
    formal_has_expected_occurrence(declared, expected, formal, false, &|expected| {
        expected.projection_inner().is_none()
    })
}

/// Result formals the expected type constrains: at least one occurrence in the declared result is
/// paired with something other than a star projection. A star states only the formal's own
/// declared bound, so a formal it alone meets has no constraint from the expected result and
/// stays open (`val s: Set<*> = mutableSetOf()` cannot infer the element type).
pub(crate) fn expected_constrained_result_formals(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    let Some((declared, expected)) = matched_result_shapes(source, signature.ret, expected) else {
        return crate::fx_hash::HashSet::default();
    };
    signature
        .formals
        .iter()
        .filter(|formal| {
            formal_has_expected_occurrence(declared, expected, formal, true, &|expected| {
                !expected.is_star_projection()
            })
        })
        .cloned()
        .collect()
}

/// The expected type a nested declared shape is compared against: a use-site `in`/`out` projection
/// only bounds the argument, so the shape inside it (`out List<String>` for `List<T>`) still
/// constrains the formals it mentions. A star states nothing about the shape and stays as is.
fn nested_expected(expected: Ty, inside_projections: bool) -> Ty {
    let expected = expected.non_null();
    match expected.kind() {
        TyKind::InProjection(inner) | TyKind::OutProjection(inner) if inside_projections => {
            inner.non_null()
        }
        _ => expected,
    }
}

/// Whether at least one occurrence of `formal` in the declared result is paired with an expected
/// type that `accepts`. `inside_projections` is whether the shape inside an `in`/`out` projection
/// is compared too, which a caller wanting equalities leaves off.
fn formal_has_expected_occurrence(
    declared: Ty,
    expected: Ty,
    formal: &str,
    inside_projections: bool,
    accepts: &dyn Fn(Ty) -> bool,
) -> bool {
    match declared.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal => accepts(expected),
        TyKind::Obj(declared_name, declared_args) => {
            match nested_expected(expected, inside_projections).kind() {
                TyKind::Obj(expected_name, expected_args)
                    if declared_name == expected_name
                        && declared_args.len() == expected_args.len() =>
                {
                    declared_args
                        .iter()
                        .zip(expected_args)
                        .any(|(&declared, &expected)| {
                            formal_has_expected_occurrence(
                                declared,
                                expected,
                                formal,
                                inside_projections,
                                accepts,
                            )
                        })
                }
                _ => false,
            }
        }
        TyKind::Fun(declared) => {
            match nested_expected(expected, inside_projections).kind() {
                TyKind::Fun(expected)
                    if declared.params.len() == expected.params.len()
                        && declared.context_count == expected.context_count
                        && declared.has_receiver == expected.has_receiver
                        && declared.suspend == expected.suspend =>
                {
                    declared.params.iter().zip(expected.params.iter()).any(
                        |(&declared, &expected)| {
                            formal_has_expected_occurrence(
                                declared,
                                expected,
                                formal,
                                inside_projections,
                                accepts,
                            )
                        },
                    ) || formal_has_expected_occurrence(
                        declared.ret,
                        expected.ret,
                        formal,
                        inside_projections,
                        accepts,
                    )
                }
                _ => false,
            }
        }
        TyKind::Nullable(declared)
        | TyKind::PlatformNullable(declared)
        | TyKind::MutabilityFlexible(declared)
        | TyKind::DefinitelyNotNull(declared) => formal_has_expected_occurrence(
            declared,
            expected.non_null(),
            formal,
            inside_projections,
            accepts,
        ),
        TyKind::InProjection(declared) | TyKind::OutProjection(declared) => {
            expected.projection_inner().is_some_and(|expected| {
                formal_has_expected_occurrence(
                    declared,
                    expected,
                    formal,
                    inside_projections,
                    accepts,
                )
            })
        }
        _ => false,
    }
}

/// Result formals bound from an expected type whose matching occurrences are all use-site
/// projections: the binding is only an upper or lower bound, so a call keeps the formal soft. A
/// binding the expected type's own shape did not produce (it came from sibling evidence or
/// another contextual source) says nothing about projections and is not projected.
pub(crate) fn projected_expected_result_formals(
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
                && formal_has_expected_occurrence(declared, expected, formal, true, &|_| true)
                && !formal_has_unprojected_expected_occurrence(declared, expected, formal)
        })
        .cloned()
        .collect()
}
