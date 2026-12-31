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
