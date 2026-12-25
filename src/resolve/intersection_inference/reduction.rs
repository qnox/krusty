//! kotlinc's `ConeTypeIntersector.intersectTypes` drops every component that is a supertype of
//! another one, so `Iterable<String> & Collection<String>` is `Collection<String>` wherever the
//! intersection comes from. Components that stay apart keep the plain intersection.

use crate::types::Ty;

/// The intersection of `parts` without the components that another component is strictly below.
pub(in crate::resolve) fn reduced(parts: &[Ty], subtype: &impl Fn(Ty, Ty) -> bool) -> Ty {
    let kept = parts
        .iter()
        .copied()
        .filter(|&part| {
            !parts
                .iter()
                .any(|&other| other != part && subtype(other, part) && !subtype(part, other))
        })
        .collect::<Vec<_>>();
    Ty::intersection(&kept)
}

impl super::Checker<'_> {
    /// The intersection of `parts` as the checker's subtype relation reduces it.
    pub(in crate::resolve) fn intersection_of(&self, parts: &[Ty]) -> Ty {
        reduced(parts, &|sub, sup| {
            crate::assignable::is_subtype(&crate::assignable::TyCtx::new(), self, sub, sup)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iterable() -> Ty {
        Ty::obj("kotlin/collections/Iterable")
    }

    fn collection() -> Ty {
        Ty::obj("kotlin/collections/Collection")
    }

    fn collection_below_iterable(sub: Ty, sup: Ty) -> bool {
        sub == sup || (sub == collection() && sup == iterable())
    }

    #[test]
    fn a_component_above_another_is_dropped_in_either_order() {
        for parts in [[iterable(), collection()], [collection(), iterable()]] {
            assert_eq!(reduced(&parts, &collection_below_iterable), collection());
        }
    }

    #[test]
    fn unrelated_components_keep_the_plain_intersection() {
        let parts = [Ty::obj("kotlin/CharSequence"), Ty::obj("kotlin/Comparable")];
        assert_eq!(
            reduced(&parts, &collection_below_iterable),
            Ty::intersection(&parts)
        );
    }
}
