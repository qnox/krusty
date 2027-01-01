//! Upper-only inference can retain an empty intersection as a low-priority candidate.

use crate::symbol_source::SymbolSource;
use crate::types::{ty_subst_keep_unbound_closed, Ty, TyKind, TyParamName};

use super::{resolution_subtype, GSigBinds};

pub(crate) struct InferredEmptyIntersection {
    pub formal: TyParamName,
    pub solution: Ty,
    pub incompatible: [Ty; 2],
    pub kind: EmptyIntersectionKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EmptyIntersectionKind {
    IncompatibleClasses,
    FinalClassAndInterface,
}

/// Solve only variables with no lower evidence. Their argument constraints and declaration bounds
/// are both supertypes of the solution. A direct lower bound or an explicit argument is already
/// fixed by the caller and must still satisfy the ordinary bound checker.
pub(crate) fn inferred_empty_intersections(
    source: &dyn SymbolSource,
    signature: &crate::libraries::GenericSig,
    bindings: &GSigBinds,
    denotable_uppers: &[(String, Ty)],
    explicit: &[Ty],
    forbid_definitely_empty: bool,
) -> Vec<InferredEmptyIntersection> {
    signature
        .formals
        .iter()
        .enumerate()
        .filter_map(|(index, formal)| {
            if explicit.get(index).is_some_and(|ty| *ty != Ty::Error) {
                return None;
            }
            let (_, argument_upper) = denotable_uppers
                .iter()
                .find(|(name, _)| name == formal.as_str())?;
            let current = bindings.get(formal).copied();
            let declared = signature.formal_bounds.get(index)?;
            let adjusted_bindings = current.filter(|ty| ty != argument_upper).map(|_| {
                let mut adjusted = bindings.clone();
                adjusted.insert(*formal, *argument_upper);
                adjusted
            });
            let bound_bindings = adjusted_bindings.as_ref().unwrap_or(bindings);
            let bounds = declared
                .iter()
                .map(|&bound| ty_subst_keep_unbound_closed(bound, bound_bindings))
                .filter(|bound| !bound.is_semantic_top())
                .collect::<Vec<_>>();
            if bounds.is_empty() || bounds.iter().any(|bound| bound.mentions_ty_param()) {
                return None;
            }
            if bounds
                .iter()
                .all(|&bound| resolution_subtype(source, *argument_upper, bound))
            {
                return None;
            }
            let solution = Ty::intersection(
                &bounds
                    .into_iter()
                    .chain(std::iter::once(*argument_upper))
                    .collect::<Vec<_>>(),
            );
            if let Some(current) = current {
                // `meet_upper_constrained_bindings` can already fold unsatisfied declaration
                // bounds into `bindings[formal]` in `[argument_upper, bounds...]` order before
                // empty-intersection diagnostics run; compare semantically against `solution`.
                let is_upper_only_solution = current == *argument_upper
                    || (resolution_subtype(source, current, solution)
                        && resolution_subtype(source, solution, current));
                if !is_upper_only_solution {
                    return None;
                }
            }
            let TyKind::Intersection(parts) = solution.non_null().kind() else {
                return None;
            };
            let (kind, incompatible) = incompatible_pair(source, &parts.parts())?;
            if forbid_definitely_empty && kind == EmptyIntersectionKind::IncompatibleClasses {
                return None;
            }
            Some(InferredEmptyIntersection {
                formal: *formal,
                solution,
                incompatible,
                kind,
            })
        })
        .collect()
}

fn incompatible_pair(
    source: &dyn SymbolSource,
    bounds: &[Ty],
) -> Option<(EmptyIntersectionKind, [Ty; 2])> {
    let mut possible = None;
    for (index, &first) in bounds.iter().enumerate() {
        let Some(first_name) = first.kotlin_class_internal() else {
            continue;
        };
        let Some(first_class) = source.classifier(first_name) else {
            continue;
        };
        let first_hierarchy = crate::symbol_resolver::applied_hierarchy(source, first);
        for &second in &bounds[index + 1..] {
            let Some(second_name) = second.kotlin_class_internal() else {
                continue;
            };
            let related = first_name == second_name
                || first_hierarchy
                    .iter()
                    .any(|(name, ..)| *name == second_name)
                || crate::symbol_resolver::applied_hierarchy(source, second)
                    .iter()
                    .any(|(name, ..)| *name == first_name);
            if related {
                continue;
            }
            let Some(second_class) = source.classifier(second_name) else {
                continue;
            };
            if !first_class.is_interface() && !second_class.is_interface() {
                return Some((EmptyIntersectionKind::IncompatibleClasses, [first, second]));
            }
            if first_class.is_final() || second_class.is_final() {
                possible = Some((
                    EmptyIntersectionKind::FinalClassAndInterface,
                    [first, second],
                ));
            }
        }
    }
    possible
}
