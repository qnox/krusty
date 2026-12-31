//! Joins that keep several unrelated most-specific common supertypes as an intersection.

use crate::assignable::TypeOracle;
use crate::fx_hash::{HashMap, HashSet};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

/// The intersection of `parts`, or the single part when only one remains.
///
/// Parts that share one classifier below `Any` approximate to it where a supertype is wanted, as
/// kotlinc's common supertype of an intersection does.
pub(super) fn intersect_parts(
    source: &dyn SymbolSource,
    oracle: &dyn TypeOracle,
    parts: &[Ty],
    visiting: &mut crate::fx_hash::HashSet<(Ty, Ty)>,
) -> Option<Ty> {
    match parts {
        [] => None,
        [single] => Some(*single),
        parts => {
            let upper = shared_classifier(source, oracle, parts, visiting);
            Some(Ty::intersection_approximated_to(parts, upper))
        }
    }
}

/// The one most specific classifier below `Any` that every part is, applied as the parts reach it.
/// Several unrelated most specific ones give way to the classifiers above them.
///
/// It reads each declared hierarchy once. Joining the parts instead would join the intersections
/// met on the way up again for every level of the hierarchy.
fn shared_classifier(
    source: &dyn SymbolSource,
    oracle: &dyn TypeOracle,
    parts: &[Ty],
    visiting: &mut crate::fx_hash::HashSet<(Ty, Ty)>,
) -> Option<Ty> {
    let hierarchies = parts
        .iter()
        .map(|part| {
            crate::symbol_resolver::applied_hierarchy(source, part.non_null())
                .into_iter()
                .map(|(owner, applied, _)| (owner, applied))
                .collect::<HashMap<_, _>>()
        })
        .collect::<Vec<_>>();
    let (first, rest) = hierarchies.split_first()?;
    let any = crate::types::wk::any();
    let mut common = first
        .keys()
        .copied()
        .filter(|owner| *owner != any && rest.iter().all(|other| other.contains_key(owner)))
        .map(|owner| {
            let ancestors = crate::symbol_resolver::applied_hierarchy(source, Ty::obj_name(owner))
                .into_iter()
                .skip(1)
                .map(|(ancestor, _, _)| ancestor)
                .collect::<HashSet<_>>();
            (owner, ancestors)
        })
        .collect::<HashMap<_, _>>();
    let owner = loop {
        let most_specific = common
            .keys()
            .copied()
            .filter(|owner| !common.values().any(|ancestors| ancestors.contains(owner)))
            .collect::<Vec<_>>();
        match most_specific.as_slice() {
            [] => return None,
            [owner] => break *owner,
            several => {
                for owner in several {
                    common.remove(owner);
                }
            }
        }
    };
    rest.iter().try_fold(first[&owner], |joined, other| {
        super::join_applied_classifier(source, oracle, owner, joined, other[&owner], visiting)
    })
}

/// The join when an operand is itself an intersection, `None` when neither operand is one.
///
/// An intersection operand is a subtype of each of its components, so every supertype common to
/// one component and the other operand is common to both; the join is their intersection.
pub(super) fn join_intersection_operand(
    source: &dyn SymbolSource,
    oracle: &dyn TypeOracle,
    left: Ty,
    right: Ty,
    visiting: &mut crate::fx_hash::HashSet<(Ty, Ty)>,
) -> Option<Option<Ty>> {
    for (intersected, other, intersected_is_left) in [(left, right, true), (right, left, false)] {
        let TyKind::Intersection(components) = intersected.non_null().kind() else {
            continue;
        };
        let any = Ty::obj("kotlin/Any");
        let mut joined = components
            .iter()
            .filter_map(|&component| {
                let (l, r) = if intersected_is_left {
                    (component, other)
                } else {
                    (other, component)
                };
                super::applied_common_supertype_unguarded(source, oracle, l, r, visiting)
            })
            .map(Ty::non_null)
            .collect::<Vec<_>>();
        // `Any` is implied by every other part; it stands alone only when no component shares more.
        if joined.iter().any(|part| *part != any) {
            joined.retain(|part| *part != any);
        }
        return Some(
            intersect_parts(source, oracle, &joined, visiting)
                .map(|joined| super::common_result_nullability(left, right, joined)),
        );
    }
    None
}

/// Whether `ty` names a classifier for the universal-supertype fallback: `Unit`, a class, or an
/// intersection of them.
pub(super) fn has_value_classifier(ty: Ty) -> bool {
    ty.non_null() == Ty::Unit
        || ty.kotlin_class_internal().is_some()
        || matches!(ty.non_null().kind(), TyKind::Intersection(_))
}

/// The join of every most-specific common classifier. Several unrelated ones (a shared superclass
/// and a shared interface) are all supertypes of both operands, and kotlinc keeps each of them as
/// an intersection.
pub(super) fn join_most_specific(
    source: &dyn SymbolSource,
    oracle: &dyn TypeOracle,
    most_specific: &[(crate::types::TypeName, Ty, Ty)],
    visiting: &mut crate::fx_hash::HashSet<(Ty, Ty)>,
) -> Option<Ty> {
    let joined = most_specific
        .iter()
        .map(|&(owner, left, right)| {
            super::join_applied_classifier(source, oracle, owner, left, right, visiting)
        })
        .collect::<Option<Vec<_>>>()?;
    intersect_parts(source, oracle, &joined, visiting)
}
