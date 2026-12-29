//! How inference reads a capture and the bound an `in` projection gives it.

use super::*;

/// Whether `ty` is a capture as a whole, possibly nullable or excluding null (`Cap & Any`, the
/// receiver of `Class<in T>.kotlin`), rather than a type holding one.
pub(super) fn is_whole_capture(ty: Ty) -> bool {
    match ty.non_null().kind() {
        TyKind::DefinitelyNotNull(original) => original.is_captured(),
        _ => ty.non_null().is_captured(),
    }
}

/// An `in X` argument stands for its capture, a supertype of `X`: a lower bound below `X` is
/// already below the capture, so joining the two leaves the projection.
pub(super) fn below_in_projection(source: &dyn SymbolSource, left: Ty, right: Ty) -> Option<Ty> {
    let oracle = SourceOracle(source);
    let context = crate::assignable::TyCtx::new();
    [(left, right), (right, left)]
        .into_iter()
        .find_map(|(projection, other)| match projection.kind() {
            TyKind::InProjection(inner) => {
                // One parameter's identity relates `T` to `T & Any`; its nullability does not.
                let keeps_null_out = crate::assignable::can_be_null(&oracle, inner)
                    || !crate::assignable::can_be_null(&oracle, other);
                (keeps_null_out
                    && crate::assignable::is_assignable(&context, &oracle, other, inner))
                .then_some(projection)
            }
            _ => None,
        })
}

/// The upper bounds `solution` offers a formal's declared bounds. An `in X` solution stands for its
/// capture, bounded by the projected classifier parameter's own bounds (`declared`) and `Any`, or
/// `Any?` when `X` is nullable and no declared bound excludes null. Any other type is its own.
pub(super) fn capture_uppers(solution: Ty, declared: Option<&Vec<Ty>>) -> Vec<Ty> {
    let TyKind::InProjection(inner) = solution.kind() else {
        return vec![solution];
    };
    let any = Ty::obj("kotlin/Any");
    let any = if matches!(inner.kind(), TyKind::Nullable(_)) {
        Ty::nullable(any)
    } else {
        any
    };
    declared
        .into_iter()
        .flatten()
        .copied()
        .chain([any])
        .collect()
}
