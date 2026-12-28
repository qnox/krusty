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
