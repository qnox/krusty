//! Expected-owner projection and classifier reachability for generic call results.

use super::*;
use crate::types::TyKind;

/// Pair the declared result with the face of the expectation it reaches. Binding and occurrence
/// classification use the same pair so a real constraint from a Java collection's read-only
/// face does not disappear when the selected call commits its result.
pub(super) fn matched_result_shapes(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> Option<(Ty, Ty)> {
    if let Some(declared) = return_shape_at_expected_owner(source, declared, expected) {
        return Some((declared, expected));
    }
    let upper = platform_flexible_upper_bound(Some(source), expected)?;
    Some((
        return_shape_at_expected_owner(source, declared, upper)?,
        upper,
    ))
}

/// The declared return restated at the expected type's own constructor. `MutableReply<T>` used where
/// `Reply<Any>` is expected relates through the applied supertype `Reply<T>`; equal constructors are
/// already comparable, and an unrelated constructor has no relation to report.
pub(super) fn return_shape_at_expected_owner(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> Option<Ty> {
    match (declared.non_null().kind(), expected.non_null().kind()) {
        (TyKind::Obj(declared_owner, _), TyKind::Obj(expected_owner, _))
            if declared_owner != expected_owner =>
        {
            receiver_hierarchy(source, declared.non_null())
                .into_iter()
                .map(|(ty, _)| ty)
                .find(|ty| {
                    ty.obj_internal()
                        .is_some_and(|owner| owner == expected_owner)
                })
        }
        // A functional interface produced where its function type is expected (a signature-stage
        // expectation for a SAM parameter) relates through its single abstract method's shape:
        // `Comparator<T>` against `(J, J) -> Int` binds `T`.
        (TyKind::Obj(..), TyKind::Fun(_)) => Some(
            super::sam::semantic_sam_signature(source, declared.non_null())
                .map_or(declared, |signature| signature.function_shape()),
        ),
        _ => Some(declared),
    }
}

/// Whether the declared result `declared` is, or is a subtype of, the classifier `expected` names.
/// A result that is not a plain classifier (a type variable) is not decided here and reaches.
pub(crate) fn result_classifier_reaches(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> bool {
    // A plain class reaches a function type only through `kotlin.Function`, the supertype every
    // function type has (`class Task : () -> Unit`): a `Sequence<T>` producer cannot become a
    // `() -> T?` argument.
    if let (TyKind::Obj(..), TyKind::Fun(_)) =
        (declared.non_null().kind(), expected.non_null().kind())
    {
        return receiver_hierarchy(source, declared.non_null())
            .into_iter()
            .any(|(ty, _)| {
                ty.obj_internal()
                    .is_some_and(|owner| owner == crate::types::KOTLIN_FUNCTION)
            });
    }
    return_shape_at_expected_owner(source, declared, expected).is_some()
}
