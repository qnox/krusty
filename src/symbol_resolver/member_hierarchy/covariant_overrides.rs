//! Covariant-return override collapsing and unrelated fake-override sibling tracking.

use super::{
    concrete_class_implements_abstract_interface, function_input_shapes_match,
    function_result_refines, overrides_through_declared_inputs,
    owners_share_intersection_component, resolution_subtype, side_by_side_result_order,
    FunctionInfo, FunctionSet, SymbolSource, Ty,
};

fn function_fake_override_sibling(
    function: &FunctionInfo,
) -> Option<crate::libraries::FakeOverrideSibling> {
    function
        .stable_declaration
        .map(crate::libraries::FakeOverrideSibling::Module)
        .or_else(|| {
            function
                .callable
                .external_identity
                .map(crate::libraries::FakeOverrideSibling::External)
        })
}

fn record_fake_override_siblings(winner: &mut FunctionInfo, loser: &FunctionInfo) {
    let winner_identity = function_fake_override_sibling(winner);
    let mut siblings = winner.fake_override_siblings.to_vec();
    for sibling in function_fake_override_sibling(loser)
        .into_iter()
        .chain(loser.fake_override_siblings.iter().copied())
    {
        if Some(sibling) != winner_identity && !siblings.contains(&sibling) {
            siblings.push(sibling);
        }
    }
    winner.fake_override_siblings = siblings.into_boxed_slice();
}

/// Collapse declarations that represent one inherited function slot. A declaration owned by a
/// subtype overrides the matching slot owned by its supertype even when both owners are direct
/// supertypes of the use-site classifier (`class B : A(), T` with `A.foo` overriding `T.foo`). For
/// sibling owners at the same receiver rung, Kotlin's covariant-return fake override keeps the
/// uniquely most-specific result. Incomparable owners/results remain separate so ordinary
/// overload/ambiguity diagnostics can reject an invalid hierarchy.
pub(super) fn retain_covariant_inherited_overrides(
    source: &dyn SymbolSource,
    functions: &mut FunctionSet,
    intersection_parts: Option<&[Ty]>,
) {
    let mut retained: Vec<FunctionInfo> = Vec::with_capacity(functions.overloads.len());
    for mut candidate in functions.overloads.drain(..) {
        let mut shadowed_by: Option<(usize, bool)> = None;
        let mut shadowed: Vec<(usize, bool)> = Vec::new();
        for (index, existing) in retained.iter().enumerate() {
            let same_provider_slot = existing
                .provider_override_slot
                .as_ref()
                .zip(candidate.provider_override_slot.as_ref())
                .is_some_and(|(existing, candidate)| existing.same_key(candidate));
            // Result covariance is asked only where an edge needs it: most pairs of a family
            // occupy different slots and never reach a result comparison.
            let candidate_result_refines_existing =
                std::cell::LazyCell::new(|| function_result_refines(source, &candidate, existing));
            let existing_result_refines_candidate =
                std::cell::LazyCell::new(|| function_result_refines(source, existing, &candidate));
            let unrelated_owners = || {
                intersection_parts.is_none()
                    && candidate.callable.owner != existing.callable.owner
                    && !resolution_subtype(
                        source,
                        Ty::obj_name(candidate.callable.owner),
                        Ty::obj_name(existing.callable.owner),
                    )
                    && !resolution_subtype(
                        source,
                        Ty::obj_name(existing.callable.owner),
                        Ty::obj_name(candidate.callable.owner),
                    )
            };
            match side_by_side_result_order(source, &candidate, existing) {
                Some(std::cmp::Ordering::Less) => {
                    shadowed.push((index, unrelated_owners()));
                    continue;
                }
                Some(std::cmp::Ordering::Greater) => {
                    shadowed_by = Some((index, unrelated_owners()));
                    break;
                }
                _ => {}
            }
            // A concrete class member implements a matching abstract interface member even when
            // the interface is reached at a shallower receiver depth, provided the interface does
            // not itself override that class (e.g., an interface declaring a `kotlin/Any` member).
            // Keep the ordinary rank rule for two classes so a nearer abstract class can still
            // re-abstract a concrete superclass member.
            let class_implements_interface = |class_fn: &FunctionInfo, iface_fn: &FunctionInfo| {
                concrete_class_implements_abstract_interface(source, class_fn, iface_fn)
                    && (same_provider_slot
                        || function_input_shapes_match(source, iface_fn, class_fn))
            };
            let candidate_class_implements_interface =
                class_implements_interface(&candidate, existing)
                    && *candidate_result_refines_existing;
            let existing_class_implements_interface =
                class_implements_interface(existing, &candidate)
                    && *existing_result_refines_candidate;
            if candidate_class_implements_interface || existing_class_implements_interface {
                let is_unrelated = unrelated_owners();
                if candidate_class_implements_interface {
                    shadowed.push((index, is_unrelated));
                    continue;
                }
                shadowed_by = Some((index, is_unrelated));
                break;
            }
            // Override inputs relate a declaration only to one its owner inherits; the shared rank
            // and owner rules below then let it shadow that declaration.
            let declared_input_override =
                |inherited: &FunctionInfo, implementation: &FunctionInfo| {
                    implementation.callable.owner != inherited.callable.owner
                        && implementation.override_inputs.is_some()
                        && resolution_subtype(
                            source,
                            Ty::obj_name(implementation.callable.owner),
                            Ty::obj_name(inherited.callable.owner),
                        )
                        && overrides_through_declared_inputs(source, inherited, implementation)
                };
            if !(function_input_shapes_match(source, existing, &candidate)
                || declared_input_override(existing, &candidate)
                || declared_input_override(&candidate, existing))
            {
                continue;
            }
            let candidate_is_subtype = *candidate_result_refines_existing;
            let existing_is_subtype = *existing_result_refines_candidate;
            let candidate_owner_overrides = candidate.callable.owner != existing.callable.owner
                && resolution_subtype(
                    source,
                    Ty::obj_name(candidate.callable.owner),
                    Ty::obj_name(existing.callable.owner),
                );
            let existing_owner_overrides = candidate.callable.owner != existing.callable.owner
                && resolution_subtype(
                    source,
                    Ty::obj_name(existing.callable.owner),
                    Ty::obj_name(candidate.callable.owner),
                );
            let unrelated_fake_override = intersection_parts.is_none()
                && !candidate_owner_overrides
                && !existing_owner_overrides
                && candidate.callable.owner != existing.callable.owner;
            // A nearer declaration reached by the same breadth-first receiver walk is an override
            // slot even while an active local classifier has no provider-published owner edge yet.
            // Unrelated direct supertypes remain at the same rank and still require the ordinary
            // owner/result comparison below.
            // Walk depth is an override only inside one classifier hierarchy. Intersection
            // components are peers: a direct member of a later component is not an override of
            // a member the earlier component inherits.
            let rank_is_override = intersection_parts.is_none_or(|parts| {
                owners_share_intersection_component(
                    source,
                    parts,
                    candidate.callable.owner,
                    existing.callable.owner,
                )
            });
            let candidate_rank_overrides =
                rank_is_override && candidate.receiver_rank < existing.receiver_rank;
            let existing_rank_overrides =
                rank_is_override && existing.receiver_rank < candidate.receiver_rank;
            let same_result = candidate_is_subtype && existing_is_subtype;
            let candidate_implements_abstract = same_result
                && candidate.receiver_rank == existing.receiver_rank
                && !candidate.flags.is_abstract
                && existing.flags.is_abstract;
            let existing_implements_abstract = same_result
                && candidate.receiver_rank == existing.receiver_rank
                && !existing.flags.is_abstract
                && candidate.flags.is_abstract;
            // An ordinary class/interface contributes one fake-override slot for unrelated
            // abstract declarations. An inferred intersection has no declaring classifier that
            // owns such a slot: keep unrelated declarations exact so defaults and provenance can
            // participate in selection. Repeated views of the same owner are still one declaration.
            let both_abstract_fake_override = same_result
                && candidate.flags.is_abstract
                && existing.flags.is_abstract
                && existing.receiver_rank == candidate.receiver_rank
                && intersection_parts
                    .is_none_or(|_| candidate.callable.owner == existing.callable.owner);
            if candidate_implements_abstract
                || (candidate_is_subtype
                    && (candidate_owner_overrides
                        || candidate_rank_overrides
                        || (existing.receiver_rank == candidate.receiver_rank
                            && !existing_is_subtype)
                        || (unrelated_fake_override
                            && existing.flags.is_abstract
                            && !existing_is_subtype)))
            {
                shadowed.push((index, unrelated_fake_override));
            } else if existing_implements_abstract
                || both_abstract_fake_override
                || (existing_is_subtype
                    && (existing_owner_overrides
                        || existing_rank_overrides
                        || (existing.receiver_rank == candidate.receiver_rank
                            && !candidate_is_subtype)
                        || (unrelated_fake_override
                            && candidate.flags.is_abstract
                            && !candidate_is_subtype)))
            {
                shadowed_by = Some((index, unrelated_fake_override));
                break;
            }
        }
        if let Some((winner_index, is_unrelated)) = shadowed_by {
            if is_unrelated {
                record_fake_override_siblings(&mut retained[winner_index], &candidate);
            }
            continue;
        }
        for &(index, is_unrelated) in &shadowed {
            if is_unrelated {
                record_fake_override_siblings(&mut candidate, &retained[index]);
            }
        }
        for (index, _) in shadowed.into_iter().rev() {
            retained.remove(index);
        }
        retained.push(candidate);
    }
    functions.overloads = retained;
}
