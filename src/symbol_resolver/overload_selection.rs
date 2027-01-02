//! Shared overload-selection outcomes and maximal-candidate retention.
//!
//! Ordinary calls normally need only selected/none/ambiguous. Diagnostics for conventions need
//! the exact tied maximal declarations, in provider order, without repeating candidate lookup.

use super::declaration_specificity::fixed_arity_then_fewer_omitted_defaults;
use super::postponed_lambda_selection::{select_with_postponed_lambda_results, LambdaResults};
use super::separately_mapped_selection::{select_separately_mapped, SeparatelyMapped};
use super::*;
use crate::types::TyKind;

/// A receiver-call candidate's nearest-first callable-tower priority: the declaration-priority tier
/// (`@kotlin.internal.HidesMembers` extensions, members, ordinary extensions), the semantic scope
/// rung with its rank inside that rung, and the receiver distance. Only equal keys compete in one
/// most-specific comparison; numeric ranks of different rungs or tiers are never compared alone.
pub(crate) type OverloadTowerRank = (u8, (u8, u32), u32);
type ReceiverRankedOverload<'a> = (OverloadTowerRank, Ty, &'a FunctionInfo);

pub(crate) enum CandidateSelectionWithTies<T> {
    None,
    Selected(T),
    Ambiguous(Vec<T>),
}

pub(crate) enum ReceiverFunctionSelection {
    None,
    Selected(Box<SelectedReceiverFunction>),
    Ambiguous(Vec<FunctionInfo>),
}

/// One selected receiver callable instantiated at its call site from a single binding set: the
/// parameter vector, the result, the applied receiver, and the type-parameter bindings that
/// produced them. The bindings are the call's solved type arguments, which the call publishes.
pub(crate) struct SelectedReceiverFunction {
    /// `FunctionInfo` alone is ~1.2 KiB; only the callable is boxed.
    pub(crate) function: Box<FunctionInfo>,
    pub(crate) params: Vec<Ty>,
    pub(crate) ret: Ty,
    pub(crate) applied_receiver: Ty,
    pub(crate) bindings: GSigBinds,
}

impl ReceiverFunctionSelection {
    /// A short label of the outcome for traces.
    pub(crate) fn outcome(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Selected(_) => "yes",
            Self::Ambiguous(_) => "ambiguous",
        }
    }
}

impl<T> CandidateSelectionWithTies<T> {
    pub(super) fn collapse(self) -> CandidateSelection<T> {
        match self {
            Self::None => CandidateSelection::None,
            Self::Selected(selected) => CandidateSelection::Selected(selected),
            Self::Ambiguous(_) => CandidateSelection::Ambiguous,
        }
    }

    pub(super) fn map<U>(self, mut f: impl FnMut(T) -> U) -> CandidateSelectionWithTies<U> {
        match self {
            Self::None => CandidateSelectionWithTies::None,
            Self::Selected(selected) => CandidateSelectionWithTies::Selected(f(selected)),
            Self::Ambiguous(tied) => {
                CandidateSelectionWithTies::Ambiguous(tied.into_iter().map(f).collect())
            }
        }
    }
}

pub(super) fn unique_most_specific<T>(
    candidates: impl IntoIterator<Item = (Vec<Ty>, T)>,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> CandidateSelection<T> {
    unique_most_specific_with_conflicts(candidates, at_least_as_specific, |_, _| false)
}

pub(super) fn unique_most_specific_with_conflicts<T>(
    candidates: impl IntoIterator<Item = (Vec<Ty>, T)>,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
    equivalent_conflicts: impl Fn(&T, &T) -> bool,
) -> CandidateSelection<T> {
    unique_most_specific_with_conflicts_and_ties(
        candidates,
        at_least_as_specific,
        equivalent_conflicts,
    )
    .collapse()
}

// Declaration-priority tiers, tried in this order and falling through whenever the tier holds no
// applicable candidate. Kotlin resolves a `@kotlin.internal.HidesMembers` extension above members
// (the annotation exists so `Iterable<T>.forEach` wins over `java.lang.Iterable.forEach(Consumer)`)
// and, as measured against kotlinc 2.4.10, above every ordinary extension level as well, whatever
// its receiver specificity or lexical distance. Members still precede ordinary extensions.
const HIDES_MEMBERS_PRIORITY: u8 = 0;
const MEMBER_PRIORITY: u8 = 1;
const EXTENSION_PRIORITY: u8 = 2;

/// Whether `callable` is prioritized above members by `@kotlin.internal.HidesMembers`. kotlinc
/// honors the annotation only for calls named by its resolve-annotation name set (`forEach` and
/// `addSuppressed`, `annotationsForResolve.kt`); any other annotated extension is an ordinary
/// extension, so a member that applies still wins over it.
pub(crate) fn hides_members(callable: &crate::libraries::LibraryCallable) -> bool {
    matches!(callable.name.as_str(), "forEach" | "addSuppressed")
        && callable
            .annotations
            .contains(&crate::types::type_name("kotlin/internal/HidesMembers"))
}

/// The receiver distance that orders candidates of one tower rung. An extension is nearer when its
/// receiver is nearer. Members of every supertype share one scope in Kotlin: overrides are already
/// collapsed by the hierarchy, so a member inherited from a farther supertype competes on equal
/// terms with a nearer one (`AbstractDecoder.f(s, previous)` does not hide `Decoder.f(s)`, and an
/// inherited `h(Int)` is not hidden by a subclass's `h(Long)`). A classifier's static namespace is
/// ranked by the class that declares it: a subclass's statics come before an inherited one's.
pub(crate) fn tower_receiver_rank(overload: &FunctionInfo) -> u32 {
    if (overload.kind == FnKind::Member && !overload.classifier_static) || overload.is_extension() {
        0
    } else {
        overload.receiver_rank
    }
}

/// The [`OverloadTowerRank`] of a candidate whose `receiver_rank` is already recorded.
pub(crate) fn callable_tower_rank(overload: &FunctionInfo) -> OverloadTowerRank {
    if overload.kind == FnKind::Member {
        (MEMBER_PRIORITY, (0, 0), tower_receiver_rank(overload))
    } else {
        extension_tower_rank(overload)
    }
}

/// The [`OverloadTowerRank`] of a candidate as the access site sees it. kotlinc's visibility error
/// is one applicability group across the tower: once no visible candidate applies, the invisible
/// ones of every scope level compete together, by tier and receiver distance, then specificity.
/// A visible candidate keeps its scope level.
pub(crate) fn site_tower_rank(rank: OverloadTowerRank, visible: bool) -> OverloadTowerRank {
    if visible {
        rank
    } else {
        (rank.0, (0, 0), rank.2)
    }
}

/// The [`OverloadTowerRank`] of an extension candidate. Extensions of one scope rung compete on
/// declaration specificity, whatever their receiver's distance from the call's receiver: kotlinc
/// does not prefer an extension on a nearer supertype over a more specific one.
pub(crate) fn extension_tower_rank(overload: &FunctionInfo) -> OverloadTowerRank {
    if overload.is_extension() && hides_members(&overload.callable) {
        (HIDES_MEMBERS_PRIORITY, (0, 0), 0)
    } else {
        (
            EXTENSION_PRIORITY,
            overload.scope_rung.selection_key(overload.scope_rank),
            0,
        )
    }
}

/// Compare fixed-arity shapes with vararg element shapes in one specificity pass.
///
/// Element expansion is included only when some candidate already matches argument
/// for argument. An empty call then still falls through to defaulted parameters
/// instead of selecting an empty vararg. When the shapes are equally specific, a
/// declaration without a vararg wins. An empty supplied shape is exact only when
/// the declaration itself has no value parameters. An exact tie that still carries
/// the vararg's array type is resolved here from the supplied element shapes.
pub(super) fn select_fixed_or_more_specific_vararg<'a>(
    source: &dyn SymbolSource,
    candidates: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
    fits: impl Fn(usize, &Ty, &CallArgKind) -> bool,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    let mut fixed = Vec::new();
    let mut elements = Vec::new();
    for (candidate, params) in candidates {
        // A contextual nested call may bind to both the raw vararg array and its element. The
        // source call supplies an element unless the recorded vararg mapper recognizes a true
        // whole-array/spread form, so classify the declared vararg shape first. Otherwise the raw
        // array can hide a narrower element before specificity runs.
        if candidate.call_sig.vararg {
            if let Some(shape) = super::candidate_vararg_shape(candidate, params, args, &fits) {
                elements.push((shape, *candidate));
                continue;
            }
        }
        if let Some(shape) = super::fixed_parameter_shape(params, args, &fits) {
            fixed.push((shape, *candidate));
        }
    }
    // No fixed declaration accepted the call argument-for-argument. Leave element
    // expansion to the later vararg pass so an empty call still prefers a default.
    if fixed.is_empty() {
        return CandidateSelectionWithTies::None;
    }
    fixed.append(&mut elements);
    declaration_specificity::retain_equivalent_applicable_extensions(
        source,
        &mut fixed,
        args,
        &at_least_as_specific,
    );
    select_equally_specific(fixed, at_least_as_specific)
}

/// Select an exact argument-for-parameter shape only from semantic types fixed by the argument's
/// own inputs. A result-only contextual producer has no exact provisional type: its enclosing
/// parameter shapes it, so it must reach the ordinary fixed/vararg declaration comparison.
pub(super) fn select_recorded_exact<'a>(
    source: &dyn SymbolSource,
    candidates: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    if args.iter().any(|argument| {
        argument.is_expected_type_callable() && !argument.result_is_input_constrained()
    }) {
        return CandidateSelectionWithTies::None;
    }
    // A lambda whose result is postponed matches exactly by its inputs alone.
    let exact =
        |parameter: &Ty, argument: &CallArgKind| match (parameter.kind(), argument.ty().kind()) {
            (TyKind::Fun(parameter), TyKind::Fun(lambda))
                if argument.is_lambda_literal() && lambda.ret == Ty::Error =>
            {
                parameter.params == lambda.params
                    && parameter.context_count == lambda.context_count
                    && parameter.has_receiver == lambda.has_receiver
                    && parameter.suspend == lambda.suspend
            }
            _ => {
                // A platform type is the same exact fit as its base: kotlinc has no exact pass
                // that a flexible `String!` instantiation could fail.
                let base = |ty: Ty| match ty.kind() {
                    TyKind::PlatformNullable(inner) => inner,
                    _ => ty,
                };
                base(*parameter) == base(argument.ty())
            }
        };
    let mut applicable = candidates
        .iter()
        .filter(|(candidate, parameters)| {
            parameters.len() == args.len()
                && parameters
                    .iter()
                    .zip(args)
                    .all(|(parameter, argument)| exact(parameter, argument))
                && (!args.is_empty() || declaration_specificity_params(candidate).is_empty())
        })
        .map(|(candidate, parameters)| (parameters.clone(), *candidate))
        .collect::<Vec<_>>();
    // A vararg twin whose expanded parameters match is exact only by that expansion. A fixed-arity
    // declaration of the same arity that does not match as exactly (a Java parameter is the
    // platform `E!` where the element is the plain `E`) is as applicable and as specific, so the
    // whole comparison decides, and it prefers the declaration without a vararg.
    if !applicable.is_empty()
        && applicable
            .iter()
            .all(|(_, candidate)| candidate.call_sig.vararg_index.is_some())
        && candidates.iter().any(|(candidate, parameters)| {
            candidate.call_sig.vararg_index.is_none() && parameters.len() == args.len()
        })
    {
        return CandidateSelectionWithTies::None;
    }
    declaration_specificity::retain_equivalent_applicable_extensions(
        source,
        &mut applicable,
        args,
        &at_least_as_specific,
    );
    select_equally_specific(
        applicable
            .into_iter()
            .map(|(_, candidate)| (declaration_specificity_params(candidate), candidate))
            .collect(),
        at_least_as_specific,
    )
}

/// Most-specific parameter shapes, then the non-vararg tie-break.
///
/// The tie-break applies only when every maximal shape can forward to every
/// other. Incomparable parameter types stay ambiguous. A library pair stays in
/// the set when only one candidate is a vararg, so equal shapes such as
/// `listOf(element)` and `listOf(vararg)` still reach that tie-break.
/// Integer adaptation has chosen these maxima. Equal shapes still prefer the
/// declaration without a vararg; incomparable adapted shapes stay ambiguous.
pub(super) fn non_vararg_among<'a>(
    candidates: &[(&'a FunctionInfo, Vec<Ty>)],
    tied: &[&'a FunctionInfo],
    src: &dyn crate::symbol_source::SymbolSource,
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    select_equally_specific(
        candidates
            .iter()
            .filter(|(candidate, _)| tied.iter().any(|tied| std::ptr::eq(*tied, *candidate)))
            .map(|(candidate, params)| (params.clone(), *candidate))
            .collect(),
        |_, left, right| {
            parameter_at_least_as_specific(src, left, right, CallArgKind::Typed(Ty::Error))
        },
    )
}

pub(super) fn select_equally_specific(
    shapes: Vec<(Vec<Ty>, &FunctionInfo)>,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> CandidateSelectionWithTies<&FunctionInfo> {
    let selection = unique_most_specific_with_conflicts_and_ties(
        shapes
            .iter()
            .map(|(shape, candidate)| (shape.clone(), *candidate)),
        &at_least_as_specific,
        |left, right| distinct_overloads(left, right),
    );
    if mutually_as_specific(&shapes, &selection, &at_least_as_specific) {
        prefer_non_vararg(selection)
    } else {
        selection
    }
}

fn mutually_as_specific<'a>(
    shapes: &[(Vec<Ty>, &'a FunctionInfo)],
    selection: &CandidateSelectionWithTies<&'a FunctionInfo>,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> bool {
    let CandidateSelectionWithTies::Ambiguous(candidates) = selection else {
        return false;
    };
    let maximal = shapes
        .iter()
        .filter(|(_, candidate)| {
            candidates
                .iter()
                .any(|tied| std::ptr::eq(*tied, *candidate))
        })
        .map(|(shape, _)| shape.as_slice())
        .collect::<Vec<_>>();
    maximal.iter().all(|left| {
        maximal.iter().all(|right| {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(*right)
                    .enumerate()
                    .all(|(position, (&left, &right))| at_least_as_specific(position, left, right))
        })
    })
}

fn prefer_non_vararg(
    selection: CandidateSelectionWithTies<&FunctionInfo>,
) -> CandidateSelectionWithTies<&FunctionInfo> {
    let CandidateSelectionWithTies::Ambiguous(candidates) = selection else {
        return selection;
    };
    let fixed = |candidate: &FunctionInfo| candidate.call_sig.vararg_index.is_none();
    let preferred = candidates
        .iter()
        .copied()
        .filter(|&candidate| {
            !candidates.iter().any(|&other| {
                fixed_arity_then_fewer_omitted_defaults(fixed(other), 0, fixed(candidate), 0)
            })
        })
        .collect::<Vec<_>>();
    match preferred.as_slice() {
        [only] => CandidateSelectionWithTies::Selected(only),
        _ => CandidateSelectionWithTies::Ambiguous(preferred),
    }
}

pub(super) fn unique_most_specific_with_conflicts_and_ties<T>(
    candidates: impl IntoIterator<Item = (Vec<Ty>, T)>,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
    equivalent_conflicts: impl Fn(&T, &T) -> bool,
) -> CandidateSelectionWithTies<T> {
    let mut applicable = Vec::new();
    for (params, candidate) in candidates {
        let equivalent =
            applicable.iter().find(|(existing, _): &&(Vec<Ty>, T)| {
                existing.len() == params.len()
                    && existing.iter().zip(&params).enumerate().all(
                        |(position, (&left, &right))| {
                            at_least_as_specific(position, left, right)
                                && at_least_as_specific(position, right, left)
                        },
                    )
            });
        if let Some((_, existing_candidate)) = equivalent {
            if !equivalent_conflicts(existing_candidate, &candidate) {
                continue;
            }
        }
        applicable.push((params, candidate));
    }
    if applicable.is_empty() {
        return CandidateSelectionWithTies::None;
    }

    let parameter_shapes = applicable
        .iter()
        .map(|(parameters, _)| parameters.as_slice())
        .collect::<Vec<_>>();
    let most_specific =
        declaration_specificity::most_specific_indices(&parameter_shapes, at_least_as_specific);
    let [selected] = most_specific.as_slice() else {
        return CandidateSelectionWithTies::Ambiguous(
            applicable
                .into_iter()
                .enumerate()
                .filter_map(|(index, (_, candidate))| {
                    most_specific.contains(&index).then_some(candidate)
                })
                .collect(),
        );
    };
    CandidateSelectionWithTies::Selected(applicable.swap_remove(*selected).1)
}

fn integer_literal_call_applies(
    params: &[Ty],
    args: &[CallArgKind],
    mut fits: impl FnMut(usize, &Ty, &CallArgKind) -> bool,
) -> Option<bool> {
    if params.len() != args.len() {
        return None;
    }
    params
        .iter()
        .zip(args)
        .enumerate()
        .try_fold(false, |adapted, (i, (&param, arg))| {
            if param == arg.ty() {
                Some(adapted)
            } else if arg.adapts_integer_literal_to(param) {
                Some(true)
            } else if fits(i, &param, arg) {
                Some(adapted)
            } else {
                None
            }
        })
}

pub(super) fn integer_literal_overload<T>(
    candidates: impl Iterator<Item = (Vec<Ty>, T)>,
    args: &[CallArgKind],
    fits: impl FnMut(usize, &Ty, &CallArgKind) -> bool,
    at_least_as_specific: impl Fn(usize, Ty, Ty, CallArgKind) -> bool,
    equivalent_conflicts: impl Fn(&T, &T) -> bool,
) -> CandidateSelection<T> {
    integer_literal_overload_with_ties(
        candidates,
        args,
        fits,
        at_least_as_specific,
        equivalent_conflicts,
    )
    .collapse()
}

pub(super) fn integer_literal_overload_with_ties<T>(
    candidates: impl Iterator<Item = (Vec<Ty>, T)>,
    args: &[CallArgKind],
    mut fits: impl FnMut(usize, &Ty, &CallArgKind) -> bool,
    at_least_as_specific: impl Fn(usize, Ty, Ty, CallArgKind) -> bool,
    equivalent_conflicts: impl Fn(&T, &T) -> bool,
) -> CandidateSelectionWithTies<T> {
    if !args.iter().any(|arg| arg.is_integer_literal()) {
        return CandidateSelectionWithTies::None;
    }
    let mut applicable = Vec::new();
    let mut has_adaptation = false;
    for (params, candidate) in candidates {
        let Some(adapted) = integer_literal_call_applies(&params, args, &mut fits) else {
            continue;
        };
        has_adaptation |= adapted;
        if let Some((_, existing_candidate)) = applicable
            .iter()
            .find(|(existing, _): &&(Vec<Ty>, T)| existing == &params)
        {
            if !equivalent_conflicts(existing_candidate, &candidate) {
                continue;
            }
        }
        applicable.push((params, candidate));
    }
    if !has_adaptation {
        return CandidateSelectionWithTies::None;
    }
    unique_most_specific_with_conflicts_and_ties(
        applicable,
        |position, left, right| {
            at_least_as_specific(
                position,
                left,
                right,
                args.get(position)
                    .unwrap_or(&CallArgKind::Typed(Ty::Error))
                    .clone(),
            )
        },
        equivalent_conflicts,
    )
}

/// Extension-selection context for [`select_overload`]: whether non-public `@InlineOnly` candidates are
/// admitted (the bytecode inliner), and the packages in scope for an extension (`None` = unscoped). Both
/// only affect EXTENSION selection — a member is always visible on its type.
#[derive(Clone, Copy)]
pub(super) struct ExtCtx<'a> {
    pub(super) fn_scope: Option<FunctionScopeRef<'a>>,
    pub(super) source: &'a dyn SymbolSource,
    pub(super) type_variables: &'a [crate::types::TyParamName],
    /// `+EagerLambdaAnalysis`: a lambda's checked result decides applicability.
    pub(super) eager_lambda_results: bool,
    /// The use site's callable visibility, when the caller has a site. Selection ranks a
    /// visibility error below every resolved candidate with it.
    pub(super) callable_access: Option<&'a dyn super::CallableAccessSite>,
}

/// One receiver call the overload selector answers: the receiver, the callee spelling, the
/// supplied value and type arguments, and the indexed convention they are written in.
#[derive(Clone, Copy)]
pub(super) struct OverloadCall<'a> {
    pub(super) recv: Ty,
    pub(super) name: &'a str,
    pub(super) args: &'a [CallArgKind],
    pub(super) type_args: &'a [Ty],
    pub(super) indexed: IndexedConvention,
}

/// The single call-overload selector for a receiver call `recv.name(args)`. It is parameterized by
/// [`FnKind`] — MEMBER and EXTENSION resolution differ only in the *calling convention* the backend emits
/// (invokevirtual with `this` vs invokestatic with the receiver as the leading arg), NOT in how the best
/// overload is chosen. The receiver is always an ATTRIBUTE, never `params[0]`: candidates are matched
/// against their LOGICAL value parameters (a member's `callable.params` are value-only; an extension's
/// prepend the receiver in the JVM emit shape, so [`logical_value_params`] strips it). Overloads are tried
/// closest-receiver-rank first, and within a rank by the ordered applicability passes below.
pub(super) fn select_overload(
    lib: &dyn SemanticPlatform,
    recv: Ty,
    name: &str,
    args: &[CallArgKind],
    type_args: &[Ty],
    kind: FnKind,
    ext: ExtCtx<'_>,
) -> Option<FunctionInfo> {
    let mut ambiguous = false;
    select_overload_tracking_with_functions(
        lib,
        OverloadCall {
            recv,
            name,
            args,
            type_args,
            indexed: IndexedConvention::Ordinary,
        },
        SelectionMode::Kind(kind),
        ext,
        None,
        &mut ambiguous,
        None,
    )
}

#[derive(Clone, Copy, Debug)]
pub(super) enum SelectionMode {
    Kind(FnKind),
    Receiver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexedConvention {
    Ordinary,
    Get,
    Set,
}

/// Project a fixed-arity indexed convention onto the operands written by indexed syntax. For
/// `set(i1, i2 = default, value)`, `receiver[i1] = value` maps to parameters `[0, 2]`; ordinary
/// positional mapping cannot express the required value after an omitted defaulted index.
fn indexed_fixed_parameter_projection(
    candidate: &FunctionInfo,
    params: &[Ty],
    argument_count: usize,
    convention: IndexedConvention,
) -> Option<Vec<Ty>> {
    let set = convention == IndexedConvention::Set;
    let parameter_indices = if set {
        let index_count = argument_count.checked_sub(1)?;
        if index_count >= params.len() {
            return None;
        }
        (0..index_count)
            .chain(std::iter::once(params.len() - 1))
            .collect::<Vec<_>>()
    } else {
        if argument_count > params.len() {
            return None;
        }
        (0..argument_count).collect::<Vec<_>>()
    };
    let defaults = candidate
        .call_sig
        .param_defaults
        .get(candidate.context_count..)
        .unwrap_or_default();
    if (0..params.len()).any(|parameter| {
        !parameter_indices.contains(&parameter)
            && !defaults.get(parameter).copied().unwrap_or(false)
    }) {
        return None;
    }
    Some(
        parameter_indices
            .into_iter()
            .map(|parameter| params[parameter])
            .collect(),
    )
}

pub(super) fn select_receiver_overload_from_functions_tracking(
    lib: &dyn SemanticPlatform,
    call: OverloadCall<'_>,
    ext: ExtCtx<'_>,
    functions: &[FunctionInfo],
) -> CandidateSelectionWithTies<FunctionInfo> {
    let mut ambiguous = false;
    let mut ambiguous_candidates = Vec::new();
    let selected = select_overload_tracking_with_functions(
        lib,
        call,
        SelectionMode::Receiver,
        ext,
        Some(functions),
        &mut ambiguous,
        Some(&mut ambiguous_candidates),
    );
    if ambiguous {
        CandidateSelectionWithTies::Ambiguous(ambiguous_candidates)
    } else if let Some(selected) = selected {
        CandidateSelectionWithTies::Selected(selected)
    } else {
        CandidateSelectionWithTies::None
    }
}

/// A receiver call's candidates, nearest tower rank first, each with the receiver it binds.
fn ranked_receiver_candidates<'f>(
    arguments: &[CallArgKind],
    recv: Ty,
    mode: SelectionMode,
    ext: ExtCtx<'_>,
    overloads: &[&'f FunctionInfo],
) -> Vec<ReceiverRankedOverload<'f>> {
    // Candidates from the scoped query are IN-SCOPE by construction: each came from a
    // `resolve_symbols` over an imported package, so its declared package is in scope even when
    // `@JvmPackageName` relocated its facade to a different JVM package (`kotlin.collections`'s
    // `UArraysKt` → `kotlin/collections/unsigned/`). Re-deriving scope from the JVM owner
    // (`fn_in_scope`) would wrongly drop those, so trust the query.
    let pre_scoped = ext.fn_scope.is_some();
    let site_rank = |rank, overload: &FunctionInfo| match ext.callable_access {
        Some(site) => site_tower_rank(rank, site.callable_visible(overload, recv)),
        None => rank,
    };
    let mut ranked: Vec<ReceiverRankedOverload<'f>> = Vec::new();
    if matches!(
        mode,
        SelectionMode::Kind(FnKind::Extension) | SelectionMode::Receiver
    ) {
        ranked.extend(
            ranked_extension_candidates(
                ext.source,
                recv,
                ext.type_variables,
                overloads
                    .iter()
                    .copied()
                    .filter(|o| pre_scoped || fn_in_scope(o, ext.fn_scope)),
            )
            .into_iter()
            .map(|(_, receiver, overload)| {
                (
                    site_rank(extension_tower_rank(overload), overload),
                    receiver,
                    overload,
                )
            }),
        );
    }
    if matches!(
        mode,
        SelectionMode::Kind(FnKind::Member) | SelectionMode::Receiver
    ) && !crate::assignable::can_be_null(&SourceOracle(ext.source), recv)
    {
        ranked.extend(
            overloads
                .iter()
                .copied()
                .filter(|o| o.kind == FnKind::Member)
                .map(|o| (site_rank(callable_tower_rank(o), o), recv, o)),
        );
    }
    CallArgKind::retain_spread_candidates(arguments, &mut ranked, |(_, _, o)| o.call_sig.vararg);
    ranked.sort_by_key(|(rank, _, _)| *rank);
    ranked
}

/// Kotlin ranks a visibility error below every resolved candidate, whatever tier either one sits
/// on: a member, extension, or top-level function the site cannot see is selected only when no
/// accessible candidate applies, and its access error is then what the caller reports, or what a
/// `@Suppress` of the visibility errors silences. An applicable extension therefore takes `b + 1`
/// from an inaccessible `B.plus`, and an accessible overload takes the call from a more specific
/// inaccessible one. The candidates the site can see, to be tried first, or `None` when the site
/// restricts nothing in `overloads`.
fn site_accessible_overloads<'f>(
    ext: ExtCtx<'_>,
    recv: Ty,
    overloads: &[&'f FunctionInfo],
) -> Option<Vec<&'f FunctionInfo>> {
    let site = ext.callable_access?;
    let accessible = overloads
        .iter()
        .copied()
        .filter(|overload| site.callable_visible(overload, recv))
        .collect::<Vec<_>>();
    (accessible.len() != overloads.len()).then_some(accessible)
}

/// Select from a receiver family whose declarations map the source arguments differently, each
/// under its own mapping ([`CandidateCall`], parallel to `functions`), answering in indices of
/// `functions`. Candidates compete rank by rank, nearest first, exactly as under a shared mapping;
/// within a rank they are compared by [`select_separately_mapped`].
pub(super) fn select_separately_mapped_receiver_overload(
    lib: &dyn SemanticPlatform,
    recv: Ty,
    calls: &[CandidateCall],
    source: &[CallArgKind],
    type_args: &[Ty],
    ext: ExtCtx<'_>,
    functions: &[FunctionInfo],
) -> CandidateSelectionWithTies<usize> {
    let family = SeparatelyMappedFamily {
        calls,
        source,
        type_args,
        functions,
    };
    let overloads = functions.iter().collect::<Vec<_>>();
    if let Some(accessible) = site_accessible_overloads(ext, recv, &overloads) {
        match select_separately_mapped_among(lib, recv, family, ext, &accessible) {
            CandidateSelectionWithTies::None => {}
            selection => return selection,
        }
    }
    select_separately_mapped_among(lib, recv, family, ext, &overloads)
}

/// A receiver family's declarations with their own argument mappings, parallel to `functions`.
#[derive(Clone, Copy)]
struct SeparatelyMappedFamily<'a> {
    calls: &'a [CandidateCall],
    source: &'a [CallArgKind],
    type_args: &'a [Ty],
    functions: &'a [FunctionInfo],
}

/// The tower walk of [`select_separately_mapped_receiver_overload`] over `overloads`, a subset of
/// the family's declarations.
fn select_separately_mapped_among(
    lib: &dyn SemanticPlatform,
    recv: Ty,
    family: SeparatelyMappedFamily<'_>,
    ext: ExtCtx<'_>,
    overloads: &[&FunctionInfo],
) -> CandidateSelectionWithTies<usize> {
    let SeparatelyMappedFamily {
        calls,
        source,
        type_args,
        functions,
    } = family;
    let src = ext.source;
    let mut by_rank: std::collections::BTreeMap<OverloadTowerRank, Vec<(usize, Vec<Ty>)>> =
        std::collections::BTreeMap::new();
    for (tower_rank, binding_receiver, o) in
        ranked_receiver_candidates(source, recv, SelectionMode::Receiver, ext, overloads)
    {
        let index = functions
            .iter()
            .position(|candidate| std::ptr::eq(candidate, o))
            .expect("a ranked receiver candidate is one of the family's declarations");
        let args = &calls[index].args;
        if !generic_function_call_admits(
            src,
            o,
            binding_receiver,
            args,
            type_args,
            ext.type_variables,
        ) {
            continue;
        }
        let arg_tys = args.iter().map(CallArgKind::ty).collect::<Vec<_>>();
        let params = apply_platform_call_parameter_nullability(
            logical_call_params(src, o, binding_receiver, args, type_args),
            &o.call_sig.platform_nullable_params,
            &arg_tys,
            o.call_sig.vararg,
        );
        by_rank.entry(tower_rank).or_default().push((index, params));
    }
    let fits = |p: &Ty, arg: &CallArgKind| receiver_argument_fits(lib, src, p, arg);
    let adapts = |p: &Ty, arg: &CallArgKind, _i: usize| arg.adapts_integer_literal_to(*p);
    for ranked in by_rank.values() {
        let entries = ranked
            .iter()
            .map(|(index, params)| SeparatelyMapped {
                function: &functions[*index],
                params,
                args: &calls[*index].args,
                call: &calls[*index],
            })
            .collect::<Vec<_>>();
        match select_separately_mapped(
            src,
            &entries,
            source,
            ext.eager_lambda_results,
            &fits,
            &adapts,
        ) {
            CandidateSelectionWithTies::None => {}
            selection => return selection.map(|entry| ranked[entry].0),
        }
    }
    CandidateSelectionWithTies::None
}

pub(super) fn select_overload_tracking_with_functions(
    lib: &dyn SemanticPlatform,
    call: OverloadCall<'_>,
    mode: SelectionMode,
    ext: ExtCtx<'_>,
    provided_functions: Option<&[FunctionInfo]>,
    ambiguous: &mut bool,
    mut ambiguous_candidates: Option<&mut Vec<FunctionInfo>>,
) -> Option<FunctionInfo> {
    let OverloadCall { recv, name, .. } = call;
    let src = ext.source;
    // EXTENSION candidates come from the ONE query — union `resolve_symbols`' function callables over the
    // in-scope packages (scope-pruned, tree-driven), so an unqualified extension binds only when its
    // facade's package is imported. No import scope → the whole-classpath `functions()` fallback
    // (removed once every consumer is scoped — task A). MEMBERS are always visible on their type.
    // A MEMBER's return can be RECEIVER-COUPLED (`Repo<Cfg>.byId(): Cfg`, a suspend `Continuation<T>`
    // bound from the receiver's type argument) — recovery the receiver-agnostic `resolve_type` cannot
    // do — so member candidates come from the platform's receiver-aware member query. EXTENSIONS come
    // from the scope-pruned `resolve_symbols` seam (empty when there is no import scope). Extension
    // candidates are BORROWED from the `Rc`-shared namespace records (kept alive in `ext_records`) —
    // deep-cloning every overload's `FunctionInfo` (params, call-sig vecs, generic sig) per call site
    // only to discard all but the winner dominated selection; only the selected overload is cloned.
    let owned_member_set;
    let owned_ext_records;
    let overloads: Vec<&FunctionInfo> = if let Some(functions) = provided_functions {
        functions.iter().collect()
    } else {
        match (mode, ext.fn_scope) {
            (SelectionMode::Kind(FnKind::Member), _) => {
                owned_member_set = members_in_hierarchy(src, recv, name).into_parts().0;
                owned_member_set.overloads.iter().collect()
            }
            (SelectionMode::Kind(FnKind::Extension), Some(scope)) => {
                owned_ext_records = symbols_in_function_scope(src, name, scope);
                owned_ext_records
                    .iter()
                    .flat_map(|record| match &record.callables {
                        crate::libraries::Callables::Functions(functions) => {
                            functions.overloads.as_slice()
                        }
                        crate::libraries::Callables::Both { functions, .. } => {
                            functions.overloads.as_slice()
                        }
                        _ => &[],
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    };
    if let Some(accessible) = site_accessible_overloads(ext, recv, &overloads) {
        let selected = select_among_overloads(
            lib,
            call,
            mode,
            ext,
            &accessible,
            ambiguous,
            ambiguous_candidates.as_deref_mut(),
        );
        if selected.is_some() || *ambiguous {
            return selected;
        }
    }
    select_among_overloads(
        lib,
        call,
        mode,
        ext,
        &overloads,
        ambiguous,
        ambiguous_candidates,
    )
}

/// The tier walk over one candidate family: declaration-priority and receiver-distance tiers,
/// each tried by the ordered applicability passes.
fn select_among_overloads(
    lib: &dyn SemanticPlatform,
    call: OverloadCall<'_>,
    mode: SelectionMode,
    ext: ExtCtx<'_>,
    overloads: &[&FunctionInfo],
    ambiguous: &mut bool,
    mut ambiguous_candidates: Option<&mut Vec<FunctionInfo>>,
) -> Option<FunctionInfo> {
    let OverloadCall {
        recv,
        name,
        args,
        type_args,
        indexed,
    } = call;
    let src = ext.source;
    // Argument assignability and candidate enumeration consume the same federated source. Access
    // control is checked after selection from the declaration metadata carried by the winner.
    let assign_src = src;
    let arg_tys: Vec<Ty> = args.iter().map(|arg| arg.ty()).collect();
    crate::trace_compiler!(
        "resolve",
        "select_overload name={name} recv={recv:?} mode={mode:?} scope={:?} cands={}",
        ext.fn_scope.map(FunctionScopeRef::package_count),
        overloads.len(),
    );
    for o in overloads {
        crate::trace_compiler!(
            "resolve",
            "  raw {name} kind={:?} recv={:?} params={:?} generic={:?} context={} required={} vararg={:?} pub={} rank={} origin={:?} owner={}",
            o.kind,
            o.semantic_receiver(),
            o.callable.params,
            o.generic_sig,
            o.context_count,
            o.call_sig.required,
            o.call_sig.vararg_index,
            o.public(),
            o.receiver_rank,
            o.callable.origin,
            o.callable.owner.render(),
        );
    }
    let mut by_rank: std::collections::BTreeMap<OverloadTowerRank, Vec<(&FunctionInfo, Vec<Ty>)>> =
        std::collections::BTreeMap::new();
    let ranked = ranked_receiver_candidates(args, recv, mode, ext, overloads);
    for (tower_rank, binding_receiver, o) in ranked {
        let lp = if indexed != IndexedConvention::Ordinary && o.call_sig.vararg_index.is_some() {
            let Some((params, _, _)) = indexed_call_shape(
                lib,
                src,
                o,
                binding_receiver,
                args,
                type_args,
                indexed == IndexedConvention::Set,
            ) else {
                crate::trace_compiler!(
                    "resolve",
                    "  drop {name} because indexed operands do not map to the declaration"
                );
                continue;
            };
            params
        } else {
            if !generic_function_call_admits(
                src,
                o,
                binding_receiver,
                args,
                type_args,
                ext.type_variables,
            ) {
                crate::trace_compiler!(
                    "resolve",
                    "  drop {name} because inferred type arguments violate declared bounds"
                );
                continue;
            }
            logical_call_params(src, o, binding_receiver, args, type_args)
        };
        let lp = apply_platform_call_parameter_nullability(
            lp,
            &o.call_sig.platform_nullable_params,
            &arg_tys,
            o.call_sig.vararg,
        );
        crate::trace_compiler!(
            "resolve",
            "  cand {name} tower_rank={tower_rank:?} logical_params={lp:?} owner={}",
            o.callable.owner.render()
        );
        by_rank.entry(tower_rank).or_default().push((o, lp));
    }
    if indexed != IndexedConvention::Ordinary {
        for cands in by_rank.values() {
            let fixed = cands
                .iter()
                .filter(|(candidate, _)| candidate.call_sig.vararg_index.is_none())
                .filter_map(|(candidate, params)| {
                    indexed_fixed_parameter_projection(candidate, params, args.len(), indexed)
                        .map(|projected| (*candidate, projected))
                })
                .collect::<Vec<_>>();
            match best_by_args(lib, assign_src, &fixed, args) {
                CandidateSelection::Selected(overload) => return Some(overload.clone()),
                CandidateSelection::Ambiguous => {
                    *ambiguous = true;
                    return None;
                }
                CandidateSelection::None => {}
            }
            let indexed_candidates = cands
                .iter()
                .filter_map(|(o, lp)| {
                    let vararg = o.call_sig.vararg_index?.checked_sub(o.context_count)?;
                    let element = lp.get(vararg)?.array_read_elem()?;
                    let trailing = usize::from(indexed == IndexedConvention::Set);
                    if vararg + 1 + trailing != lp.len() {
                        return None;
                    }
                    let index_count = args.len().checked_sub(trailing)?;
                    let mut expanded = lp[..vararg].to_vec();
                    expanded.extend(std::iter::repeat_n(
                        element,
                        index_count.checked_sub(vararg)?,
                    ));
                    if indexed == IndexedConvention::Set {
                        expanded.push(*lp.last()?);
                    }
                    Some((*o, expanded))
                })
                .collect::<Vec<_>>();
            match best_by_args(lib, assign_src, &indexed_candidates, args) {
                CandidateSelection::Selected(overload) => return Some(overload.clone()),
                CandidateSelection::Ambiguous => {
                    *ambiguous = true;
                    return None;
                }
                CandidateSelection::None => {}
            }
        }
        return None;
    }
    for cands in by_rank.values() {
        match best_by_args_with_ties(lib, assign_src, cands, args, ext.eager_lambda_results) {
            CandidateSelectionWithTies::Selected(overload) => return Some(overload.clone()),
            CandidateSelectionWithTies::Ambiguous(candidates) => {
                *ambiguous = true;
                if let Some(ambiguous_candidates) = &mut ambiguous_candidates {
                    ambiguous_candidates.extend(candidates.into_iter().cloned());
                }
                return None;
            }
            CandidateSelectionWithTies::None => {}
        }
    }
    // Vararg ELEMENT-expansion pass: a call passing loose elements (or nothing) where a
    // candidate declares a vararg (`"a.b".trim('.')` against `trim(vararg chars: Char)` — the
    // logical param is the ARRAY; `split('.')` against `split(vararg delimiters: Char,
    // ignoreCase: Boolean = false, limit: Int = 0)` — params after the vararg are reachable
    // only by name, so they must be defaulted). Two tiers per rank: EXACT element matches
    // first (`Char` argument selects the `Char` vararg over the `String` one, mirroring
    // most-specific selection), then platform/source-assignable elements.
    let vararg_shape = |o: &FunctionInfo, lp: &[Ty], exact: bool| -> Option<Vec<Ty>> {
        // A suspend callee's element-form vararg call would route the $default emission
        // outside the CPS pass's coverage — skip (unresolved), never ICE.
        if o.flags.suspend {
            return None;
        }
        let vararg_index = o.call_sig.vararg_index?;
        let array = lp.get(vararg_index).copied()?;
        let elem = array.array_read_elem()?;
        let applicable = args.len() >= vararg_index
            && lp[..vararg_index].iter().zip(args).all(|(p, a)| {
                let ty = a.ty();
                if let Some(fits) = a.lambda_literal_fits_function(assign_src, *p) {
                    fits
                } else {
                    fun_arg_matches(assign_src, p, &ty, false)
                        || semantic_arg_assignable(assign_src, p, &ty)
                        || a.binds_result_to(assign_src, *p)
                }
            })
            && args[vararg_index..].iter().all(|a| {
                let ty = a.ty();
                // A SPREAD argument (`*xs`) fits the vararg's ARRAY type; a plain one, the element.
                let expected = if a.is_spread() { array } else { elem };
                ty == expected
                    || (!exact
                        && (semantic_arg_assignable(assign_src, &expected, &ty)
                            || a.binds_result_to(assign_src, expected)))
            })
            && (vararg_index + 1..lp.len()).all(|index| o.call_sig.param_has_default(index));
        applicable.then(|| {
            let mut shape = lp[..vararg_index].to_vec();
            shape.extend(args[vararg_index..].iter().map(|argument| {
                if argument.is_spread() {
                    array
                } else {
                    elem
                }
            }));
            shape
        })
    };
    for exact in [true, false] {
        for cands in by_rank.values() {
            let applicable = cands
                .iter()
                .filter_map(|(candidate, parameters)| {
                    vararg_shape(candidate, parameters, exact).map(|shape| (*candidate, shape))
                })
                .collect::<Vec<_>>();
            match best_by_args_with_ties(
                lib,
                assign_src,
                &applicable,
                args,
                ext.eager_lambda_results,
            ) {
                CandidateSelectionWithTies::Selected(candidate) => return Some(candidate.clone()),
                CandidateSelectionWithTies::Ambiguous(candidates) => {
                    *ambiguous = true;
                    if let Some(ambiguous_candidates) = &mut ambiguous_candidates {
                        ambiguous_candidates.extend(candidates.into_iter().cloned());
                    }
                    return None;
                }
                CandidateSelectionWithTies::None => {}
            }
        }
    }
    None
}

pub(super) fn generic_bounds_admit(
    src: &dyn SymbolSource,
    generic_sig: Option<&GenericSig>,
    receiver: Ty,
    args: &[Ty],
    type_args: &[Ty],
) -> bool {
    let Some(gsig) = generic_sig else {
        return true;
    };
    let mut binds = seeded_gsig_binds(gsig, type_args);
    let mut inferred = GSigBinds::default();
    if let Some(declared_receiver) = gsig.receiver {
        unify_inferred_ty_impl(Some(src), declared_receiver, receiver, &mut inferred);
    }
    for (&parameter, &argument) in gsig.params.iter().zip(args) {
        unify_inferred_ty_impl(Some(src), parameter, argument, &mut inferred);
    }
    merge_generic_bindings_from(Some(src), gsig, type_args, &mut binds, inferred);
    generic_bindings_satisfy_bounds(gsig, &binds, |actual, bound| {
        actual == bound
            || crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &SourceOracle(src),
                actual,
                bound,
            )
    })
}

/// Validate a function candidate's complete generic inference policy. Bounds and
/// `@OnlyInputTypes` are both declaration-owned constraints and must be decided before overload
/// ranking; otherwise a synthesized common supertype can make an inapplicable member/extension win
/// and the checker discovers the mismatch only after committing the wrong target.
pub(super) fn generic_function_call_admits(
    src: &dyn SymbolSource,
    overload: &FunctionInfo,
    receiver: Ty,
    arguments: &[CallArgKind],
    type_args: &[Ty],
    enclosing: &[crate::types::TyParamName],
) -> bool {
    generic_call_admission(
        src,
        overload,
        Some(receiver),
        arguments,
        type_args,
        enclosing,
    ) == CallAdmission::Admitted
}

/// What a function candidate's complete generic inference policy decides for a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CallAdmission {
    Admitted,
    /// The call is otherwise applicable, but its solution for this `@OnlyInputTypes` formal is no
    /// input of the call: kotlinc's `TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR`.
    OnlyInputTypes(crate::types::TyParamName),
    Rejected,
}

/// [`generic_function_call_admits`] with the reason a rejection is the `@OnlyInputTypes` policy.
pub(crate) fn generic_call_admission(
    src: &dyn SymbolSource,
    overload: &FunctionInfo,
    receiver: Option<Ty>,
    arguments: &[CallArgKind],
    type_args: &[Ty],
    enclosing: &[crate::types::TyParamName],
) -> CallAdmission {
    let signature = overload.semantic_signature();
    if !signature.admits_explicit_type_arguments(type_args.len()) {
        return CallAdmission::Rejected;
    }
    let mut bindings = seeded_gsig_binds(&signature, type_args);
    if let (Some(declared_receiver), Some(receiver)) = (signature.receiver, receiver) {
        unify_receiver_from_symbols(src, declared_receiver, receiver, &mut bindings);
    }
    let receiver_bindings = bindings.clone();
    let value_start = overload.context_count.min(signature.params.len());
    let actuals = signature.params[value_start..]
        .iter()
        .zip(arguments)
        .enumerate()
        .filter_map(|(value_parameter, (&declared, argument))| {
            let parameter = value_start + value_parameter;
            if !overload
                .call_sig
                .parameter_contributes_to_inference(parameter)
            {
                return None;
            }
            if !argument.contributes_type_to_inference() {
                return None;
            }
            Some((
                parameter,
                argument.inference_type(src, declared),
                argument.is_spread(),
            ))
        })
        .collect::<Vec<_>>();
    let only_input_actuals = signature.params[value_start..]
        .iter()
        .zip(arguments)
        .enumerate()
        .filter_map(|(value_parameter, (_, argument))| {
            let parameter = value_start + value_parameter;
            overload
                .call_sig
                .parameter_contributes_to_inference(parameter)
                .then(|| (parameter, argument.clone(), argument.is_spread()))
        })
        .collect::<Vec<_>>();
    let inferred = infer_generic_call_bindings_from_symbols(
        src,
        &signature,
        actuals.iter().copied(),
        overload.call_sig.vararg_index,
    );
    merge_call_argument_bindings(
        src,
        &signature,
        type_args,
        &receiver_bindings,
        &mut bindings,
        inferred,
    );
    let call = OnlyInputCall {
        source: src,
        signature: &signature,
        receiver,
        arguments: &only_input_actuals,
        vararg_index: overload.call_sig.vararg_index,
        expected_result: None,
    };
    let formals = &overload.call_sig.only_input_type_formals;
    if let Some(formal) = only_input_types_violation(call, formals, type_args, &bindings) {
        return CallAdmission::OnlyInputTypes(formal);
    }
    let subtype = |actual: Ty, bound: Ty| resolution_subtype(src, actual, bound);
    let witnesses = signature
        .receiver
        .zip(receiver)
        .into_iter()
        .map(|(declared, actual)| (declared, actual, None))
        .chain(actuals.iter().map(|&(parameter, actual, _)| {
            (
                signature.params[parameter],
                actual,
                arguments.get(parameter - value_start),
            )
        }))
        .collect::<Vec<_>>();
    if apply_only_input_type_bindings(call, formals, type_args, &mut bindings)
        && (generic_bindings_satisfy_bounds(&signature, &bindings, subtype)
            || generic_bound_failures_wait_on(&signature, &bindings, enclosing, subtype))
        && generic_witnesses_satisfy_bounds(&signature, &bindings, witnesses, subtype)
    {
        CallAdmission::Admitted
    } else {
        CallAdmission::Rejected
    }
}

pub(super) fn generic_bounds_admit_slots(
    src: &dyn SymbolSource,
    generic_sig: Option<&GenericSig>,
    call_sig: &CallSig,
    receiver: Ty,
    slots: &[Option<Ty>],
    whole_array_vararg: bool,
    type_args: &[Ty],
) -> bool {
    let Some(gsig) = generic_sig else {
        return true;
    };
    let mut binds = seeded_gsig_binds(gsig, type_args);
    // `whole_array_vararg` says the vararg slot holds a spread or named whole array, which
    // constrains the array declaration itself rather than its element.
    // The receiver and the value arguments are one constraint set: a lambda parameter declared as a
    // supertype of the receiver (`closeable.use { g: Supertype -> }`) is a contravariant use that
    // bounds `T` from above, not a lower bound that widens `T` past its declared bound.
    let inferred = infer_generic_call_bindings_with_receiver_from_symbols(
        src,
        gsig,
        gsig.receiver.map(|_| receiver),
        slots.iter().enumerate().filter_map(|(index, argument)| {
            call_sig
                .parameter_contributes_to_inference(index)
                .then(|| argument.map(|argument| (index, argument, whole_array_vararg)))
                .flatten()
        }),
        call_sig.vararg_index,
    );
    merge_generic_bindings_from(Some(src), gsig, type_args, &mut binds, inferred);
    let actuals = slots
        .iter()
        .enumerate()
        .filter_map(|(parameter, argument)| {
            call_sig
                .parameter_contributes_to_inference(parameter)
                .then(|| argument.map(|argument| (parameter, CallArgKind::Typed(argument), false)))
                .flatten()
        })
        .collect::<Vec<_>>();
    apply_only_input_type_bindings(
        OnlyInputCall {
            source: src,
            signature: gsig,
            receiver: Some(receiver),
            arguments: &actuals,
            vararg_index: call_sig.vararg_index,
            expected_result: None,
        },
        &call_sig.only_input_type_formals,
        type_args,
        &mut binds,
    ) && generic_bindings_satisfy_bounds(gsig, &binds, |actual, bound| {
        actual == bound
            || crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &SourceOracle(src),
                actual,
                bound,
            )
    })
}

/// LOGICAL value parameters of an overload — what a call site's arguments are matched against, with the
/// receiver excluded (it is an attribute). Member/top-level `callable.params` are already value-only; an
/// extension's `callable.params` prepend the receiver in the JVM emit shape, so bind the generic signature
/// to `recv` and drop the leading receiver, preferring each parameter's value-class LOGICAL type over its
/// erased underlying (`Id` over `kotlin/String`).
pub(super) fn logical_value_params(
    source: &dyn SymbolSource,
    o: &FunctionInfo,
    recv: Ty,
    type_args: &[Ty],
) -> Vec<Ty> {
    let semantic = o.semantic_signature();
    let mut binds = seeded_gsig_binds(&semantic, type_args);
    if let Some(recv_sig) = semantic.receiver {
        unify_ty(recv_sig, recv, &mut binds);
    }
    let params = semantic
        .params
        .iter()
        .map(|parameter| {
            instantiate_slot(
                source,
                Some(&semantic),
                *parameter,
                &binds,
                TypePosition::In,
                UnboundSpecialization::Preserve,
            )
        })
        .collect::<Vec<_>>();
    params[o.context_count.min(params.len())..].to_vec()
}

/// Infer a call's bindings from its argument types. Kotlin integer literals are adaptable
/// constraints, not fixed `Int`s: the non-literal arguments solve first, and a literal that adapts to
/// what they already fixed adds no competing lower bound (`13` against `S = Byte` from a
/// `Column<Byte>`). With no other evidence the literal stays `Int`, as in `identity(0)`.
fn infer_call_bindings_adapting_integer_literals<'a>(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, Ty, bool, &'a CallArgKind)>,
    vararg_index: Option<usize>,
) -> GSigBinds {
    let actuals = actuals.into_iter().collect::<Vec<_>>();
    if !actuals
        .iter()
        .any(|(_, _, _, argument)| argument.is_integer_literal())
    {
        return infer_generic_call_bindings_from_symbols(
            source,
            signature,
            actuals
                .into_iter()
                .map(|(parameter, actual, whole_array, _)| (parameter, actual, whole_array)),
            vararg_index,
        );
    }
    let preliminary = infer_generic_call_bindings_from_symbols(
        source,
        signature,
        actuals
            .iter()
            .filter(|(_, _, _, argument)| !argument.is_integer_literal())
            .map(|&(parameter, actual, whole_array, _)| (parameter, actual, whole_array)),
        vararg_index,
    );
    infer_generic_call_bindings_from_symbols(
        source,
        signature,
        actuals
            .into_iter()
            .filter(|&(parameter, actual, whole_array, argument)| {
                !argument.is_integer_literal()
                    || !integer_literal_adapts_to_existing_bindings(
                        source,
                        signature,
                        (parameter, actual, whole_array),
                        vararg_index,
                        &preliminary,
                        |target| argument.adapts_integer_literal_to(target),
                    )
            })
            .map(|(parameter, actual, whole_array, _)| (parameter, actual, whole_array)),
        vararg_index,
    )
}

/// Logical value parameters specialized by the complete call constraint set. Extension receivers and
/// arguments constrain the same declaration formals, so shaping them in separate passes can freeze a
/// bottom receiver result (`() -> Nothing`) before a concrete lambda supplies `String`.
pub(super) fn logical_call_params(
    source: &dyn SymbolSource,
    overload: &FunctionInfo,
    receiver: Ty,
    arguments: &[CallArgKind],
    type_arguments: &[Ty],
) -> Vec<Ty> {
    logical_call_parameters_and_bindings(source, overload, receiver, arguments, type_arguments).0
}

pub(super) fn logical_call_parameters_and_bindings(
    source: &dyn SymbolSource,
    overload: &FunctionInfo,
    receiver: Ty,
    arguments: &[CallArgKind],
    type_arguments: &[Ty],
) -> (Vec<Ty>, GSigBinds) {
    let signature = overload.semantic_signature();
    let mut bindings = seeded_gsig_binds(&signature, type_arguments);
    if let Some(declared_receiver) = signature.receiver {
        // The receiver is matched through its supertypes: a `List<E>` receiver binds the `T` of
        // `Collection<T>.plus`. A structural-only match leaves `T` open, so a collection argument
        // alone would fix it and `plus(element: T)` would out-rank `plus(elements: Iterable<T>)`.
        unify_receiver_from_symbols(source, declared_receiver, receiver, &mut bindings);
    }
    // A receiver occurrence fixes the callable formal before value arguments are considered:
    // `String : Comparable<String>` makes the `T` in
    // `fun <T> Comparable<T>.compareTo(other: T)` exactly `String`. Joining a later `Int`
    // argument into that binding as the common supertype `Any` would rewrite the receiver to
    // `Comparable<Any>` and admit a call the receiver does not implement. Bottom is the sole open
    // receiver constraint: `() -> Nothing` may still be refined by a concrete value argument.
    let receiver_bindings = bindings.clone();
    let inferred = infer_call_bindings_adapting_integer_literals(
        source,
        &signature,
        // The arguments are the ones written at the call site: leading context parameters are
        // supplied from scope, so they take no argument and the declaration indices that follow
        // them stay the declaration's own.
        signature
            .params
            .iter()
            .enumerate()
            .skip(overload.context_count)
            .zip(arguments)
            .filter_map(|((parameter, &declared), argument)| {
                // A result-only nested call is not an input constraint; argument checking
                // propagates the selected parameter into it. A nested call whose own inputs
                // already fixed the result (`listOf(value)`, `xs.map { B(it) }`) is evidence:
                // `Collection<T>.plus` joins that element type with the receiver instead of
                // pinning `T` to the receiver alone.
                argument.supplies_fixed_argument_type().then_some((
                    parameter,
                    argument.inference_type(source, declared),
                    argument.is_spread(),
                    argument,
                ))
            }),
        overload.call_sig.vararg_index,
    );
    merge_call_argument_bindings(
        source,
        &signature,
        type_arguments,
        &receiver_bindings,
        &mut bindings,
        inferred,
    );
    let parameters = signature
        .params
        .iter()
        .map(|parameter| {
            instantiate_slot(
                source,
                Some(&signature),
                *parameter,
                &bindings,
                TypePosition::In,
                UnboundSpecialization::Preserve,
            )
        })
        .collect::<Vec<_>>();
    (
        parameters[overload.context_count.min(parameters.len())..].to_vec(),
        bindings,
    )
}

/// Specialize a declaration for Kotlin's indexed-set operand convention. The final written operand
/// binds the final value parameter after all loose index operands bind the preceding vararg element.
pub(super) fn indexed_call_shape(
    lib: &dyn SemanticPlatform,
    source: &dyn SymbolSource,
    overload: &FunctionInfo,
    receiver: Ty,
    arguments: &[CallArgKind],
    type_arguments: &[Ty],
    set: bool,
) -> Option<(Vec<Ty>, Ty, GSigBinds)> {
    let signature = overload.semantic_signature();
    let value_start = overload.context_count.min(signature.params.len());
    let vararg = overload.call_sig.vararg_index?;
    let logical_vararg = vararg.checked_sub(value_start)?;
    // Defaults between the vararg and value are valid Kotlin, but synthetic operator-call lowering
    // cannot realize omitted default slots yet. Keep selection aligned with that handoff.
    let trailing = usize::from(set);
    if vararg + 1 + trailing != signature.params.len() {
        return None;
    }
    let index_arguments = if set {
        arguments.split_last()?.1
    } else {
        arguments
    };
    if index_arguments.len() < logical_vararg {
        return None;
    }

    let mut bindings = seeded_gsig_binds(&signature, type_arguments);
    if let Some(declared_receiver) = signature.receiver {
        unify_receiver_from_symbols(source, declared_receiver, receiver, &mut bindings);
    }
    let receiver_bindings = bindings.clone();
    let value_parameter = signature.params.len() - 1;
    let actuals = arguments
        .iter()
        .enumerate()
        .filter_map(|(source_index, argument)| {
            if !argument.supplies_fixed_argument_type() {
                return None;
            }
            let parameter = if source_index < logical_vararg {
                value_start + source_index
            } else if set && source_index + 1 == arguments.len() {
                value_parameter
            } else {
                vararg
            };
            let declared = *signature.params.get(parameter)?;
            let whole_array = argument.is_spread();
            let expected = if parameter == vararg && !whole_array {
                declared.array_read_elem().unwrap_or(declared)
            } else {
                declared
            };
            Some((
                parameter,
                argument.inference_type(source, expected),
                whole_array,
                argument,
            ))
        });
    let inferred =
        infer_call_bindings_adapting_integer_literals(source, &signature, actuals, Some(vararg));
    merge_call_argument_bindings(
        source,
        &signature,
        type_arguments,
        &receiver_bindings,
        &mut bindings,
        inferred,
    );
    if !generic_bindings_satisfy_bounds(&signature, &bindings, |actual, bound| {
        resolution_subtype(source, actual, bound)
    }) {
        return None;
    }
    let params = signature.params[value_start..]
        .iter()
        .map(|parameter| {
            instantiate_slot(
                source,
                Some(&signature),
                *parameter,
                &bindings,
                TypePosition::In,
                UnboundSpecialization::Preserve,
            )
        })
        .collect::<Vec<_>>();
    let inferred_ret = if overload.is_extension() {
        specialize_signature_output_type(source, signature.ret, &bindings)
    } else {
        instantiate_slot(
            source,
            Some(&signature),
            signature.ret,
            &bindings,
            TypePosition::Out,
            UnboundSpecialization::Preserve,
        )
    };
    let ret = if overload.is_extension() {
        specialized_extension_return(lib, overload, inferred_ret)
    } else {
        overload
            .ret
            .apply(signature.apply_return_policy(lib, inferred_ret))
    };
    Some((params, ret, bindings))
}

/// Whether `left` is at least as specific as `right` for `arg`.
///
/// Numeric parameters that are not subtypes of one another still have a specificity order: every
/// signed integer is at least as specific as every unsigned integer, `Int` as `Long`/`Short`/`Byte`,
/// `Short` as `Byte`, `UInt` as `ULong`/`UShort`/`UByte`, `UShort` as `UByte`, and `Double` as
/// `Float`. The relation compares the parameter types. It is not limited to a `Nothing` argument;
/// `Nothing` (and an integer literal) is what makes several of those parameters applicable at once.
/// Pairs kotlinc leaves unordered, such as `Short` and `Long` or `Int` and `Double`, stay tied.
/// The comparison is per argument, so a mixed call and a family of more than two candidates use
/// the same relation.
pub(crate) fn parameter_at_least_as_specific(
    src: &dyn SymbolSource,
    left: Ty,
    right: Ty,
    arg: CallArgKind,
) -> bool {
    left == right
        || (left == arg.ty() && arg.adapts_integer_literal_to(right))
        || semantic_arg_assignable(src, &right, &left)
        || numeric_parameter_at_least_as_specific(left, right)
        || crate::numeric_class::is_more_specific(src, left, right)
}

/// kotlinc's non-subtype numeric specificity. `specific` and `general` are parameter types.
/// Nullability is outside the order: `Int?` is at least as specific as `Long`, and `Int` as
/// `Long?`, when both parameters are applicable.
/// `nullable_numeric_specificity_matches_kotlinc_diagnostics` records kotlinc 2.4.21's complete
/// diagnostic list for both directions.
pub(super) fn numeric_parameter_at_least_as_specific(specific: Ty, general: Ty) -> bool {
    let specific = specific.non_null();
    let general = general.non_null();
    if signed_integer(specific) && unsigned_integer(general) {
        return true;
    }
    matches!(
        (specific, general),
        (Ty::Int, Ty::Long | Ty::Short | Ty::Byte)
            | (Ty::Short, Ty::Byte)
            | (Ty::UInt, Ty::ULong | Ty::UShort | Ty::UByte)
            | (Ty::UShort, Ty::UByte)
            | (Ty::Double, Ty::Float)
    )
}

fn signed_integer(ty: Ty) -> bool {
    matches!(ty, Ty::Byte | Ty::Short | Ty::Int | Ty::Long)
}

fn unsigned_integer(ty: Ty) -> bool {
    matches!(ty, Ty::UByte | Ty::UShort | Ty::UInt | Ty::ULong)
}

/// Assignability through the SOURCE symbol federation (module classes first): a module-declared
/// class passed where a library member expects its (library) supertype — `class V : Thread()` into
/// `take(Thread)` — is invisible to the platform oracle, which only walks classpath supertypes.
pub(super) fn semantic_arg_assignable(src: &dyn SymbolSource, param: &Ty, arg: &Ty) -> bool {
    // Preserve a lexical type parameter's identity before consulting its upper bound. In
    // particular, `T?` is always assignable to the same `T?`; reducing the target to `Any?` first
    // loses that proof for nullable value-class applications inside a generic SAM result.
    if param == arg {
        return true;
    }
    if let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = param.non_null().kind() {
        if *arg == Ty::Null {
            return param.admits_null();
        }
        let expected = if param.is_nullable() {
            Ty::nullable(bound)
        } else {
            bound
        };
        return crate::assignable::is_assignable(
            &crate::assignable::TyCtx::new(),
            &SourceOracle(src),
            *arg,
            expected,
        );
    }
    crate::assignable::is_assignable(
        &crate::assignable::TyCtx::new(),
        &SourceOracle(src),
        *arg,
        *param,
    )
}

pub(super) fn distinct_source_declarations(left: &FunctionInfo, right: &FunctionInfo) -> bool {
    match (left.stable_declaration, right.stable_declaration) {
        (Some(left), Some(right)) => left != right,
        _ => {
            left.source_key.is_some()
                && right.source_key.is_some()
                && left.source_key != right.source_key
        }
    }
}

/// Whether two candidates with equal compared parameters are two overloads rather than one
/// declaration reached twice: distinct source declarations, or a library pair of which only one is
/// a vararg (`listOf(element)` and `listOf(vararg elements)`), which the non-vararg tie-break
/// decides, or of which only one declares type parameters of its own (`assertThat(Boolean)` and
/// `assertThat(T : Comparable<*>)` at `T := Boolean`), which the generic tie-break decides, or which
/// declare different receivers (`AndCombinator<A>.and` and `AndCombinator<Tuple2<T1, T2>>.and`),
/// which the declaration comparison decides. A copy of one declaration has the same type parameters
/// and receiver wherever it is reached.
fn distinct_overloads(left: &FunctionInfo, right: &FunctionInfo) -> bool {
    distinct_source_declarations(left, right)
        || left.call_sig.vararg_index.is_some() != right.call_sig.vararg_index.is_some()
        || left.semantic_signature().formals.is_empty()
            != right.semantic_signature().formals.is_empty()
        || declared_receivers_differ(left, right)
}

/// Whether both are extensions and the receivers differ once each declaration's own
/// type parameters are named by position: a copy of one declaration reached through another module
/// has the same receiver over its own copies of the type parameters.
fn declared_receivers_differ(left: &FunctionInfo, right: &FunctionInfo) -> bool {
    use crate::libraries::FnKind;
    if left.kind != FnKind::Extension || right.kind != FnKind::Extension {
        return false;
    }
    let positional = |function: &FunctionInfo| {
        let signature = function.semantic_signature();
        let receiver = signature.receiver?;
        let bindings = signature
            .formals
            .iter()
            .enumerate()
            .map(|(index, formal)| {
                (
                    crate::types::TyParamName::from(formal),
                    Ty::ty_param(
                        &format!("\0receiver-formal:{index}"),
                        Ty::nullable(Ty::obj("kotlin/Any")),
                    ),
                )
            })
            .collect::<GSigBinds>();
        Some(ty_subst(receiver, &bindings))
    };
    matches!((positional(left), positional(right)), (Some(left), Some(right)) if left != right)
}

fn source_aware_most_specific_with_ties<'a, I>(
    candidates: I,
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> CandidateSelectionWithTies<&'a FunctionInfo>
where
    I: Iterator<Item = (Vec<Ty>, &'a FunctionInfo)> + Clone,
{
    unique_most_specific_with_conflicts_and_ties(candidates, at_least_as_specific, |left, right| {
        distinct_source_declarations(left, right)
    })
}

/// Kotlin compares only the parameters the supplied arguments map to; a parameter left to its
/// default takes no part. Of two applicable declarations whose compared parameters are identical,
/// the one omitting fewer defaults wins (`mk()` binds `mk(source = null)` over
/// `mk(id = "", source = null)`). Declarations with different compared parameters are left to
/// specificity.
fn fewest_omitted_defaults_per_supplied_shape<'a>(
    applicable: Vec<(Vec<Ty>, &'a FunctionInfo)>,
    args: &[CallArgKind],
) -> Vec<(Vec<Ty>, &'a FunctionInfo)> {
    let compared = |params: &[Ty]| {
        params
            .iter()
            .zip(args)
            .filter(|(_, argument)| !argument.is_omitted_default())
            .map(|(parameter, _)| *parameter)
            .collect::<Vec<_>>()
    };
    let omitted = |params: &[Ty]| {
        params.len().saturating_sub(args.len())
            + args
                .iter()
                .filter(|argument| argument.is_omitted_default())
                .count()
    };
    let keys = applicable
        .iter()
        .map(|(params, _)| (compared(params), omitted(params)))
        .collect::<Vec<_>>();
    applicable
        .into_iter()
        .zip(&keys)
        .filter(|(_, (shape, count))| {
            !keys
                .iter()
                .any(|(other_shape, other_count)| other_shape == shape && other_count < count)
        })
        .map(|(candidate, _)| candidate)
        .collect()
}

/// Applicable candidates whose instantiated shapes do not order are still ordered by their
/// declarations, as kotlinc ranks them (see [`super::declaration_dominance_maxima`]): `l.h(l)` reads
/// `Collection<Int>?` against the vararg element `Int` once both are instantiated, but the
/// declarations order. A vararg standing for several arguments keeps the tie.
fn by_declaration_specificity<'a>(
    src: &dyn SymbolSource,
    tied: Vec<&'a FunctionInfo>,
    arguments: usize,
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    match super::declaration_specificity::unique_by_declaration_specificity(
        src,
        &tied,
        |candidate| candidate,
        arguments,
    ) {
        Some(selected) => CandidateSelectionWithTies::Selected(selected),
        // kotlinc's second pass: a non-generic declaration is more specific than a generic one.
        None => super::declaration_specificity::discriminate_generics(
            CandidateSelectionWithTies::Ambiguous(tied),
            |candidate| !candidate.semantic_signature().formals.is_empty(),
        ),
    }
}

fn declaration_specificity_params(candidate: &FunctionInfo) -> Vec<Ty> {
    let signature = candidate.semantic_signature();
    let mut params = signature
        .params
        .iter()
        .skip(candidate.context_count.min(signature.params.len()))
        .map(|parameter| ty_subst(*parameter, &GSigBinds::default()))
        .collect::<Vec<_>>();
    let vararg = candidate
        .call_sig
        .vararg_index
        .and_then(|index| index.checked_sub(candidate.context_count));
    if let Some(index) = vararg {
        if let Some(element) = params.get(index).and_then(|array| array.array_read_elem()) {
            params[index] = element;
        }
    }
    params
}

/// Pick the best overload whose logical value parameters accept `args`, in Kotlin applicability order:
/// exact, then widened or arity fits, then an omitted-default prefix, then a trailing lambda.
pub(crate) fn best_by_args<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    cands: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
) -> CandidateSelection<&'a FunctionInfo> {
    best_by_args_with_ties(lib, src, cands, args, false).collapse()
}

/// A shared positional family under [`select_with_postponed_lambda_results`].
fn best_by_args_with_ties<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    cands: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
    eager_lambda_results: bool,
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    let functions = cands
        .iter()
        .map(|(candidate, _)| *candidate)
        .collect::<Vec<_>>();
    let postponed = args
        .iter()
        .map(CallArgKind::with_postponed_lambda_result)
        .collect::<Vec<_>>();
    select_with_postponed_lambda_results(
        &functions,
        args,
        eager_lambda_results,
        |candidate, position| cands[candidate].1.get(position).copied(),
        |indices, results| {
            let subset = indices
                .iter()
                .map(|&index| cands[index].clone())
                .collect::<Vec<_>>();
            let args = match results {
                LambdaResults::Postponed => &postponed,
                LambdaResults::Checked => args,
            };
            best_by_args_by_priority_with_ties(lib, src, &subset, args).map(|selected| {
                indices
                    .iter()
                    .copied()
                    .find(|&index| std::ptr::eq(cands[index].0, selected))
                    .expect("a selection answers with one of the candidates it was given")
            })
        },
    )
    .map(|index| cands[index].0)
}

pub(super) fn low_priority_in_overload_resolution(candidate: &FunctionInfo) -> bool {
    candidate
        .callable
        .annotations
        .contains(&crate::types::type_name(
            "kotlin/internal/LowPriorityInOverloadResolution",
        ))
}

/// Whether a function is of the lower priority tier for these arguments: it is declared
/// `@LowPriorityInOverloadResolution`, or [`low_priority_parameters`] holds for its parameters.
pub(super) fn low_priority_candidate(
    src: &dyn SymbolSource,
    function: &FunctionInfo,
    params: &[Ty],
    args: &[CallArgKind],
) -> bool {
    low_priority_in_overload_resolution(function)
        || low_priority_parameters(
            src,
            params,
            function
                .call_sig
                .vararg_index
                .and_then(|index| index.checked_sub(function.context_count)),
            args,
        )
}

/// Whether an argument reaches its parameter only through an empty intersection. A `vararg`
/// element is compared with the element type.
pub(super) fn low_priority_parameters(
    src: &dyn SymbolSource,
    params: &[Ty],
    vararg: Option<usize>,
    args: &[CallArgKind],
) -> bool {
    args.iter().enumerate().any(|(position, argument)| {
        value_parameter_of_argument(vararg, params.len(), args.len(), position)
            .and_then(|index| {
                let parameter = *params.get(index)?;
                if vararg == Some(index) && !argument.is_spread() {
                    parameter.array_read_elem()
                } else {
                    Some(parameter)
                }
            })
            .is_some_and(|parameter| argument.infers_empty_intersection_at(src, parameter))
    })
}

/// Low-priority candidates compete only when no other candidate is selected or ambiguous.
/// `select` answers in the elements of the tier it is given.
pub(super) fn select_by_priority_tier<T: Copy>(
    candidates: &[T],
    low_priority: impl Fn(T) -> bool,
    select: impl Fn(&[T]) -> CandidateSelectionWithTies<T>,
) -> CandidateSelectionWithTies<T> {
    let (low, ordinary): (Vec<T>, Vec<T>) = candidates
        .iter()
        .copied()
        .partition(|&candidate| low_priority(candidate));
    match select(&ordinary) {
        CandidateSelectionWithTies::None => select(&low),
        selected => selected,
    }
}

fn best_by_args_by_priority_with_ties<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    cands: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    select_by_priority_tier(
        &(0..cands.len()).collect::<Vec<_>>(),
        |index| low_priority_candidate(src, cands[index].0, &cands[index].1, args),
        |tier| {
            let tier_cands = tier
                .iter()
                .map(|&index| cands[index].clone())
                .collect::<Vec<_>>();
            best_by_args_at_priority_with_ties(lib, src, &tier_cands, args).map(|selected| {
                tier.iter()
                    .copied()
                    .find(|&index| std::ptr::eq(cands[index].0, selected))
                    .expect("a selection answers with one of the candidates it was given")
            })
        },
    )
    .map(|index| cands[index].0)
}

/// Whether `arg` fits a receiver-call candidate's parameter `p`.
fn receiver_argument_fits(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    p: &Ty,
    arg: &CallArgKind,
) -> bool {
    if arg.is_omitted_default() || arg.constructible_as(*p) {
        return true;
    }
    let sam = p.non_null().fun_arity().is_none() && sam_arg_matches(src, *p, arg);
    if arg.is_lambda_literal() && arg.ty() == Ty::Error {
        return untyped_lambda_pertinent(lib, src, *p);
    }
    if let Some(fits) = arg.lambda_literal_fits_function(src, *p) {
        return fits;
    }
    let function_like_fits = || {
        arg.function_type()
            .filter(|function| *function != arg.ty())
            .is_some_and(|function| {
                arg_fits_platform(lib, p, &function) || semantic_arg_assignable(src, p, &function)
            })
    };
    sam || fun_arg_matches(src, p, &arg.ty(), false)
        || semantic_arg_assignable(src, p, &arg.ty())
        || (arg.ty() == Ty::Null && p.non_null().is_ty_param())
        || function_like_fits()
        || arg.binds_result_to(src, *p)
}

/// The best candidates at one priority; declarations that the instantiated shapes leave tied are
/// still ordered by their own declarations, as kotlinc ranks them.
fn best_by_args_at_priority_with_ties<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    cands: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    match instantiated_shape_selection(lib, src, cands, args) {
        CandidateSelectionWithTies::Ambiguous(tied) => {
            by_declaration_specificity(src, tied, args.len())
        }
        decided => decided,
    }
}

fn instantiated_shape_selection<'a>(
    lib: &dyn SemanticPlatform,
    src: &dyn SymbolSource,
    cands: &[(&'a FunctionInfo, Vec<Ty>)],
    args: &[CallArgKind],
) -> CandidateSelectionWithTies<&'a FunctionInfo> {
    // Exact passes see runtime types; literal provenance only drives the adaptation passes.
    let arg_tys: Vec<Ty> = args.iter().map(|arg| arg.ty()).collect();
    let adapts = |p: &Ty, arg: &CallArgKind, _i: usize| arg.adapts_integer_literal_to(*p);
    let fits =
        |_position: usize, p: &Ty, arg: &CallArgKind| receiver_argument_fits(lib, src, p, arg);
    match select_recorded_exact(src, cands, args, |_, left, right| {
        parameter_at_least_as_specific(src, left, right, CallArgKind::Typed(Ty::Error))
    }) {
        CandidateSelectionWithTies::Selected(candidate) => {
            return CandidateSelectionWithTies::Selected(candidate);
        }
        CandidateSelectionWithTies::Ambiguous(candidates)
            if candidates
                .iter()
                .all(|candidate| candidate.call_sig.vararg_index.is_none()) =>
        {
            return CandidateSelectionWithTies::Ambiguous(candidates);
        }
        CandidateSelectionWithTies::Ambiguous(_) | CandidateSelectionWithTies::None => {}
    }
    match integer_literal_overload_with_ties(
        cands
            .iter()
            .map(|(candidate, params)| (params.clone(), *candidate)),
        args,
        |position, param, arg| fits(position, param, arg),
        |_position, left, right, arg| parameter_at_least_as_specific(src, left, right, arg),
        |left, right| distinct_overloads(left, right),
    ) {
        CandidateSelectionWithTies::Selected(candidate) => {
            return CandidateSelectionWithTies::Selected(candidate);
        }
        CandidateSelectionWithTies::Ambiguous(candidates) => {
            return non_vararg_among(cands, &candidates, src);
        }
        CandidateSelectionWithTies::None => {}
    }
    // The argument's runtime type, without integer-literal provenance. Literal adaptation stays in
    // its own pass; a `Nothing` argument still reaches the shared specificity relation.
    let specificity = |position: usize, left: Ty, right: Ty| {
        let argument = args
            .get(position)
            .map(|argument| CallArgKind::Typed(argument.ty()))
            .unwrap_or(CallArgKind::Typed(Ty::Error));
        parameter_at_least_as_specific(src, left, right, argument)
    };

    // Contextual nested calls use this same comparison. Keeping them in a fixed-only pre-pass
    // would discard an applicable vararg element shape before specificity can compare it.
    match select_fixed_or_more_specific_vararg(src, cands, args, fits, specificity) {
        CandidateSelectionWithTies::Selected(candidate) => {
            return CandidateSelectionWithTies::Selected(candidate);
        }
        CandidateSelectionWithTies::Ambiguous(candidates) => {
            return by_declaration_specificity(src, candidates, args.len());
        }
        CandidateSelectionWithTies::None => {}
    }

    let omitted_applicable = fewest_omitted_defaults_per_supplied_shape(
        cands
            .iter()
            .filter_map(|(candidate, params)| {
                (candidate.call_sig.required == 0 || candidate.call_sig.required <= args.len())
                    .then(|| {
                        omitted_parameter_shape(params, args, |position, param, arg| {
                            fits(position, param, arg) || adapts(param, arg, position)
                        })
                        .map(|shape| (shape, *candidate))
                    })
                    .flatten()
            })
            .collect(),
        args,
    );
    match source_aware_most_specific_with_ties(omitted_applicable.into_iter(), specificity) {
        CandidateSelectionWithTies::Selected(candidate) => {
            return CandidateSelectionWithTies::Selected(candidate);
        }
        CandidateSelectionWithTies::Ambiguous(candidates) => {
            return by_declaration_specificity(src, candidates, args.len());
        }
        CandidateSelectionWithTies::None => {}
    }

    if matches!(args.last(), Some(arg) if arg.ty().fun_arity().is_some()) {
        match source_aware_most_specific_with_ties(
            cands.iter().filter_map(|(candidate, params)| {
                let last = params.len().checked_sub(1)?;
                let prefix = args.len().checked_sub(1)?;
                let lambda_fits = prefix <= last && fits(last, &params[last], args.last().unwrap());
                let defaults_fit = (prefix..last)
                    .all(|i| candidate.call_sig.param_has_default(i))
                    || candidate.call_sig.required <= prefix;
                let prefix_fits = params[..prefix.min(params.len())]
                    .iter()
                    .zip(&arg_tys[..prefix])
                    .enumerate()
                    .all(|(i, (param, _arg))| {
                        fits(i, param, &args[i]) || adapts(param, &args[i], i)
                    });
                crate::trace_compiler!(
                    "resolve",
                    "trailing lambda candidate={} prefix={prefix} last={last} lambda_fits={lambda_fits} defaults_fit={defaults_fit} prefix_fits={prefix_fits} expected={:?} actual={:?}",
                    candidate.callable.name,
                    params[last],
                    args.last(),
                );
                (prefix <= last && lambda_fits && defaults_fit && prefix_fits)
                    .then(|| (params.clone(), *candidate))
            }),
            specificity,
        ) {
            CandidateSelectionWithTies::Selected(candidate) => {
                return CandidateSelectionWithTies::Selected(candidate);
            }
            CandidateSelectionWithTies::Ambiguous(candidates) => {
                return CandidateSelectionWithTies::Ambiguous(candidates)
            }
            CandidateSelectionWithTies::None => {}
        }
    }

    // At the candidate's OWN vararg slot: a slot-mapped call (`split(",", ignoreCase = false)`
    // against `split(vararg String, Boolean, Int)`) keeps the element at that slot, and a
    // non-final vararg is not the last parameter.
    source_aware_most_specific_with_ties(
        cands.iter().filter_map(|(candidate, params)| {
            candidate.call_sig.vararg.then(|| {
                candidate_vararg_shape(candidate, params, args, |position, param, arg| {
                    fits(position, param, arg) || adapts(param, arg, position)
                })
                .map(|shape| (shape, *candidate))
            })?
        }),
        specificity,
    )
}

/// A lambda argument (`Ty::Fun`) matches a decoded function-typed parameter of the same arity.
/// Providers must expose callable shape from metadata; source resolution never derives it from a
/// runtime classifier's spelling.
pub(super) fn fun_arg_matches(
    src: &dyn SymbolSource,
    param: &Ty,
    arg: &Ty,
    lambda_literal: bool,
) -> bool {
    // A nullable function value fits only a parameter that admits `null`, and is then matched
    // like the function type under it.
    if arg.is_nullable() && !param.admits_null() {
        return false;
    }
    let Some(arg_arity) = arg.non_null().fun_arity() else {
        return false;
    };
    let param = param.non_null();
    // A lambda literal declares only value parameters: `{ name -> }` fits `Scope.(String) -> Unit`,
    // whose receiver and context parameters bind implicitly. It must not match by raw total
    // arity against a receiver/context function type with fewer value parameters (`{ a, b -> }`
    // is not `Scope.(A) -> Unit`). Function values still convert by total arity.
    if lambda_literal {
        let (TyKind::Fun(param_sig), TyKind::Fun(lambda)) = (param.kind(), arg.kind()) else {
            return false;
        };
        let implicit = if lambda.has_receiver || lambda.context_count > 0 {
            if param_sig.has_receiver != lambda.has_receiver
                || param_sig.context_count != lambda.context_count
            {
                return false;
            }
            0
        } else {
            param_sig.context_count + usize::from(param_sig.has_receiver)
        };
        return param_sig.params.len().saturating_sub(implicit) == lambda.params.len()
            && param_sig
                .params
                .iter()
                .skip(implicit)
                .zip(&lambda.params)
                .all(|(passed, declared)| {
                    matches!(*declared, Ty::Error)
                        || passed.non_null().is_ty_param()
                        || declared.non_null().is_ty_param()
                        || resolution_subtype(src, *passed, *declared)
                })
            && fun_return_compatible(src, param, *arg, true);
    }
    param.fun_arity().is_some_and(|pn| pn == arg_arity)
        && fun_return_compatible(src, param, *arg, false)
}

/// A function-typed argument fits a function-typed parameter's RETURN. A parameter `(T) -> R` with a
/// CONCRETE `R` (`sumOfInt`'s `(T) -> Int`) accepts ONLY a lambda whose body returns that `R` — this is
/// how a `@OverloadResolutionByLambdaReturnType` group (whose overloads share value params and differ only
/// in the selector's return) is resolved: the lambda's return is just another parameter of the check. A
/// type-variable / erased-`Any` parameter return (an ordinary generic HOF `(T) -> R`), or an unresolved
/// lambda body, stays permissive so normal HOFs keep matching.
pub(super) fn fun_return_compatible(
    src: &dyn SymbolSource,
    param: Ty,
    arg: Ty,
    allow_unit_coercion: bool,
) -> bool {
    let (Some(pr), Some(ar)) = (param.fun_ret(), arg.fun_ret()) else {
        return true;
    };
    if pr.non_null().is_ty_param()
        || matches!(pr, Ty::Error)
        || pr
            .non_null()
            .obj_internal()
            .is_some_and(|n| n == crate::types::wk::any())
        || (allow_unit_coercion && pr == Ty::Unit)
    {
        return true;
    }
    if matches!(ar, Ty::Error | Ty::Nothing) {
        return true;
    }
    if pr.non_null() == ar.non_null() {
        return true;
    }
    semantic_arg_assignable(src, &pr, &ar)
}

#[cfg(test)]
mod tests {
    use super::{
        select_fixed_or_more_specific_vararg, CandidateSelectionWithTies,
        ReceiverFunctionSelection, SelectedReceiverFunction,
    };
    use crate::libraries::{CallSig, FnKind, FunctionInfo, LibraryCallable};
    use crate::types::Ty;

    fn candidate(name: &str, parameter: Ty, vararg: bool) -> FunctionInfo {
        let callable = LibraryCallable::library(
            "fixture/OverloadsKt",
            name,
            vec![parameter],
            Ty::String,
            Ty::String,
            "(Ljava/lang/Object;)Ljava/lang/String;",
        );
        let mut candidate = FunctionInfo::plain(FnKind::TopLevel, None, callable);
        if vararg {
            candidate.call_sig = CallSig {
                required: 1,
                vararg: true,
                vararg_index: Some(0),
                ..Default::default()
            };
        }
        candidate
    }

    #[test]
    fn a_receiver_selection_carries_a_pointer_to_its_callable() {
        use std::mem::size_of;
        assert!(
            size_of::<ReceiverFunctionSelection>()
                <= size_of::<SelectedReceiverFunction>() + size_of::<usize>()
        );
        assert!(size_of::<SelectedReceiverFunction>() < size_of::<FunctionInfo>() / 4);
    }

    #[test]
    fn receiver_declaration_specificity_cannot_discard_the_only_applicable_candidate() {
        use crate::libraries::EmptySymbolSource;

        let extension = |parameter| {
            FunctionInfo::plain(
                FnKind::Extension,
                Some(Ty::String),
                LibraryCallable::library(
                    "fixture/OverloadsKt",
                    "pick",
                    vec![Ty::String, parameter],
                    Ty::String,
                    Ty::String,
                    "(Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;",
                ),
            )
        };
        let general = extension(Ty::nullable(Ty::obj_name(crate::types::wk::any())));
        let specific = extension(Ty::String);
        let candidates = [
            (&general, vec![Ty::nullable(Ty::String)]),
            (&specific, vec![Ty::String]),
        ];
        let args = [super::CallArgKind::Typed(Ty::Null)];
        let equivalent = |_, left: Ty, right: Ty| left.non_null() == right.non_null();

        // The two mapped shapes compare equally, but applicability still distinguishes their
        // nullability. Applying declaration specificity to the input family loses the only fit.
        let mut before_applicability = candidates
            .iter()
            .map(|(candidate, parameters)| (parameters.clone(), *candidate))
            .collect::<Vec<_>>();
        super::declaration_specificity::retain_equivalent_applicable_extensions(
            &EmptySymbolSource,
            &mut before_applicability,
            &args,
            equivalent,
        );
        assert!(matches!(
            before_applicability.as_slice(),
            [(_, candidate)] if std::ptr::eq(*candidate, &specific)
        ));

        let selected = select_fixed_or_more_specific_vararg(
            &EmptySymbolSource,
            &candidates,
            &args,
            |_, parameter, argument| argument.ty() == Ty::Null && parameter.admits_null(),
            equivalent,
        );
        assert!(matches!(
            selected,
            CandidateSelectionWithTies::Selected(candidate)
                if std::ptr::eq(candidate, &general)
        ));
    }

    #[test]
    fn contextual_vararg_uses_its_element_before_its_raw_array() {
        let root = Ty::obj("fixture/Root");
        let leaf = Ty::obj("fixture/Leaf");
        let fixed = candidate("pick", root, false);
        let vararg = candidate("pick", Ty::array(leaf), true);
        let candidates = [(&fixed, vec![root]), (&vararg, vec![Ty::array(leaf)])];
        let args = [super::CallArgKind::Typed(Ty::Error)];

        let selected = select_fixed_or_more_specific_vararg(
            &crate::libraries::EmptySymbolSource,
            &candidates,
            &args,
            |_, _, _| true,
            |_, left, right| left == right || (left == leaf && right == root),
        );

        assert!(matches!(
            selected,
            CandidateSelectionWithTies::Selected(candidate)
                if std::ptr::eq(candidate, &vararg)
        ));
    }

    #[test]
    fn lambda_literal_keeps_nested_formal_checks_strict_and_accepts_flexible_java_function() {
        let formal_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let list_of_t = Ty::obj_args("kotlin/collections/List", &[formal_t]);
        let param_nested = Ty::fun(vec![list_of_t], Ty::Unit);
        let lambda_string = Ty::fun(vec![Ty::String], Ty::Unit);
        assert!(!super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &param_nested,
            &lambda_string,
            true,
        ));

        let ret_nested = Ty::fun(vec![], list_of_t);
        let lambda_ret_string = Ty::fun(vec![], Ty::String);
        assert!(!super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &ret_nested,
            &lambda_ret_string,
            true,
        ));

        let flexible_java_fn0 = Ty::platform_nullable(Ty::fun(vec![], formal_t));
        let lambda_ret_int = Ty::fun(vec![], Ty::Int);
        assert!(super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &flexible_java_fn0,
            &lambda_ret_int,
            true,
        ));

        let builder = Ty::obj("Builder");
        let plain_two_arg_param = Ty::fun(vec![builder, Ty::Int], Ty::Unit);
        let shaped_receiver_lambda =
            Ty::fun_with_shape(vec![builder, Ty::Int], Ty::Unit, 0, true, false);
        assert!(!super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &plain_two_arg_param,
            &shaped_receiver_lambda,
            true,
        ));

        let receiver_param_with_flag =
            Ty::fun_with_shape(vec![builder, Ty::Int], Ty::Unit, 0, true, false);
        assert!(super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &receiver_param_with_flag,
            &shaped_receiver_lambda,
            true,
        ));

        let unshaped_two_arg_lambda = Ty::fun(vec![Ty::Error, Ty::Error], Ty::Error);
        assert!(!super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &receiver_param_with_flag,
            &unshaped_two_arg_lambda,
            true,
        ));

        let config_int = Ty::obj_args("Config", &[Ty::Int]);
        let config_t = Ty::obj_args("Config", &[formal_t]);
        let param_config_int = Ty::fun(vec![config_int], Ty::Unit);
        let lambda_rigid_config_t = Ty::fun(vec![config_t], Ty::Unit);
        assert!(!super::fun_arg_matches(
            &crate::libraries::EmptySymbolSource,
            &param_config_int,
            &lambda_rigid_config_t,
            true,
        ));
    }
}
