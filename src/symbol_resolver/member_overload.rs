//! The overload of a member or constructor declaration selected for a source argument list.

use crate::libraries::{LibraryMember, SemanticPlatform};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

use super::overload_selection::{low_priority_parameters, select_by_priority_tier};
use super::{
    apply_platform_call_parameter_nullability, fixed_parameter_shape, integer_literal_overload,
    omitted_parameter_shape, parameter_at_least_as_specific, resolution_subtype,
    specialized_member_params, unique_most_specific, vararg_parameter_shape_at, CallArgKind,
    CandidateSelection, CandidateSelectionWithTies,
};

fn logical_params(member: &LibraryMember, args: &[CallArgKind], type_args: &[Ty]) -> Vec<Ty> {
    apply_platform_call_parameter_nullability(
        specialized_member_params(member, args, type_args),
        &member.call_sig.platform_nullable_params,
        &args.iter().map(|arg| arg.ty()).collect::<Vec<_>>(),
        member.call_sig.vararg,
    )
}

/// The declaration named `name` that `args` select, ordinary candidates before low-priority ones.
pub(super) fn best_callable_member_overload<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    candidates: impl Iterator<Item = &'a LibraryMember>,
    name: &str,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Option<&'a LibraryMember> {
    let named = candidates
        .filter(|member| member.name == name)
        .collect::<Vec<_>>();
    let selected = select_by_priority_tier(
        &(0..named.len()).collect::<Vec<_>>(),
        |index| {
            low_priority_parameters(
                src,
                &logical_params(named[index], args, type_args),
                named[index].call_sig.vararg_index,
                args,
            )
        },
        |tier| {
            let tier_members = tier.iter().map(|&index| named[index]).collect::<Vec<_>>();
            match most_specific_member(lib, src, &tier_members, args, type_args) {
                CandidateSelection::None => CandidateSelectionWithTies::None,
                CandidateSelection::Ambiguous => CandidateSelectionWithTies::Ambiguous(Vec::new()),
                CandidateSelection::Selected(member) => CandidateSelectionWithTies::Selected(
                    tier.iter()
                        .copied()
                        .find(|&index| std::ptr::eq(named[index], member))
                        .expect("a selection answers with one of the candidates it was given"),
                ),
            }
        },
    );
    match selected {
        CandidateSelectionWithTies::Selected(index) => Some(named[index]),
        CandidateSelectionWithTies::None | CandidateSelectionWithTies::Ambiguous(_) => None,
    }
}

fn most_specific_member<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    named: &[&'a LibraryMember],
    args: &[CallArgKind],
    type_args: &[Ty],
) -> CandidateSelection<&'a LibraryMember> {
    let named = named.iter().copied();
    let adapts = |p: &Ty, arg: &CallArgKind, _i: usize| arg.adapts_integer_literal_to(*p);
    let fits =
        |_position: usize, param: &Ty, arg: &CallArgKind| arg.fits_parameter(lib, src, *param);
    let logical = |member: &LibraryMember| logical_params(member, args, type_args);
    // Literal provenance lives beside the type, so exact probes see the ordinary runtime `Int`.
    let arg_tys: Vec<Ty> = args.iter().map(|arg| arg.ty()).collect();
    if let Some(exact) = named.clone().find(|member| logical(member) == arg_tys) {
        return CandidateSelection::Selected(exact);
    }
    match integer_literal_overload(
        named.clone().map(|member| (logical(member), member)),
        args,
        |position, param, arg| fits(position, param, arg),
        |_position, left, right, arg| {
            parameter_at_least_as_specific(src, left, right, arg)
                || resolution_subtype(src, left, right)
        },
        |_, _| false,
    ) {
        CandidateSelection::Selected(member) => return CandidateSelection::Selected(member),
        CandidateSelection::Ambiguous => return CandidateSelection::Ambiguous,
        CandidateSelection::None => {}
    }
    match unique_most_specific(
        named.clone().filter_map(|member| {
            fixed_parameter_shape(&logical(member), args, |position, param, arg| {
                fits(position, param, arg)
            })
            .map(|shape| (shape, member))
        }),
        |_, left, right| resolution_subtype(src, left, right),
    ) {
        CandidateSelection::Selected(member) => return CandidateSelection::Selected(member),
        CandidateSelection::Ambiguous => return CandidateSelection::Ambiguous,
        CandidateSelection::None => {}
    }
    match unique_most_specific(
        named.clone().filter_map(|member| {
            let params = logical(member);
            (args.len()..params.len())
                .all(|position| member.call_sig.param_has_default(position))
                .then(|| {
                    omitted_parameter_shape(&params, args, |i, param, arg| {
                        fits(i, param, arg) || adapts(param, arg, i)
                    })
                    .map(|shape| (shape, member))
                })
                .flatten()
        }),
        |_, left, right| resolution_subtype(src, left, right),
    ) {
        CandidateSelection::Selected(member) => return CandidateSelection::Selected(member),
        CandidateSelection::Ambiguous => return CandidateSelection::Ambiguous,
        CandidateSelection::None => {}
    }
    unique_most_specific(
        named.filter_map(|member| {
            let params = logical(member);
            let vararg_index = member.call_sig.vararg_index?;
            vararg_parameter_shape_at(
                &params,
                args,
                vararg_index,
                &member.call_sig.param_defaults,
                |i, param, arg| fits(i, param, arg) || adapts(param, arg, i),
            )
            .map(|shape| (shape, member))
        }),
        |_, left, right| resolution_subtype(src, left, right),
    )
}
