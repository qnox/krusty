//! Pure call-expectation projection for postponed signature arguments and nested contextual calls.

use crate::fir::{
    IntegerLiteralBounds, ResolvedTy, SigCallArgumentExpectation, SigCallArgumentProbe,
};
use crate::libraries::{map_call_args, CallSig, FunctionInfo, ParameterSlots};
use crate::symbol_resolver::{CallArgKind, SymbolResolver};
use crate::types::{InlineParameterModifier, Ty, TyKind};

/// A selected candidate's parameters specialised against the call's typed arguments, and the lower
/// bounds its integer-literal arguments give its formals. A callable-reference argument beside them
/// makes the literals soft in the specialisation and bounds in the reference's selection. The
/// parameters are `None` for a non-generic candidate.
pub(crate) fn contextual_candidate_parameters(
    resolver: &SymbolResolver<'_>,
    selected: &FunctionInfo,
    kinds: &[CallArgKind],
    type_arguments: &[Ty],
    arguments: &[SigCallArgumentProbe<'_>],
    expected: Option<Ty>,
) -> (Option<Vec<Ty>>, IntegerLiteralBounds) {
    let beside_reference = arguments.iter().any(|argument| {
        matches!(
            argument,
            SigCallArgumentProbe::PostponedCallableReference { .. }
        )
    });
    (
        resolver.contextual_call_parameters(
            selected,
            kinds,
            type_arguments,
            beside_reference,
            expected,
        ),
        crate::symbol_resolver::contextual_call_parameters::integer_literal_lower_bounds_beside(
            selected,
            kinds,
            beside_reference,
        ),
    )
}

/// A selected candidate's functional parameter shapes, which of them run in the caller's frame, and
/// the lower bounds its integer-literal arguments give its formals: everything the postponed
/// arguments of one call are contextualized from.
pub(crate) struct CandidateShape {
    parameters: Vec<Ty>,
    inlined: Vec<bool>,
    bounds: IntegerLiteralBounds,
}

impl CandidateShape {
    /// The shape of `selected` for a call with `arguments`. Its contextual parameters, when it has
    /// any, replace the `provisional` ones; the first `skipped` are not value parameters.
    pub(crate) fn new(
        resolver: &SymbolResolver<'_>,
        selected: &FunctionInfo,
        call: (&[CallArgKind], &[Ty], &[SigCallArgumentProbe<'_>]),
        provisional: Vec<Ty>,
        skipped: usize,
        expected: Option<Ty>,
    ) -> Self {
        let (kinds, type_arguments, arguments) = call;
        let (contextual, bounds) = contextual_candidate_parameters(
            resolver,
            selected,
            kinds,
            type_arguments,
            arguments,
            expected,
        );
        let parameters = contextual.unwrap_or(provisional);
        let value_parameters = parameters
            .get(skipped.min(parameters.len())..)
            .unwrap_or_default();
        let (parameters, inlined) =
            functional_parameters_and_inlined(resolver, selected, value_parameters.iter().copied());
        Self {
            parameters,
            inlined,
            bounds,
        }
    }

    /// The expectations of the call's postponed arguments. A candidate without named, defaulted or
    /// variadic parameters maps by the caller's `slots` when it has them.
    pub(crate) fn expectations(
        &self,
        arguments: &[SigCallArgumentProbe<'_>],
        call_sig: &CallSig,
        slots: Option<&[Option<usize>]>,
        trailing_lambda: bool,
        refresh_typed_postponed: bool,
    ) -> Option<Box<[SigCallArgumentExpectation]>> {
        match slots {
            Some(slots)
                if call_sig.param_names.is_empty()
                    && call_sig.param_defaults.is_empty()
                    && call_sig.vararg_index.is_none() =>
            {
                Some(postponed_expectations_beside(
                    arguments,
                    slots,
                    &self.parameters,
                    &self.inlined,
                    &self.bounds,
                    refresh_typed_postponed,
                ))
            }
            _ => postponed_call_expectations_beside(
                arguments,
                &self.parameters,
                call_sig,
                &self.inlined,
                trailing_lambda,
                &self.bounds,
                refresh_typed_postponed,
            ),
        }
    }
}

/// The name each probed source argument carries, in source order.
pub(crate) fn probe_argument_names(arguments: &[SigCallArgumentProbe<'_>]) -> Vec<Option<String>> {
    arguments
        .iter()
        .map(|argument| argument.name().map(str::to_owned))
        .collect()
}

/// Whether argument probing still needs candidate parameters to materialize a postponed value.
/// Ordinary typed arguments are complete and final selection owns their applicability; a typed
/// contextual call is provisional and must receive the selected parameter before re-evaluation.
pub(crate) fn call_expectation_lookup_required(
    arguments: &[SigCallArgumentProbe<'_>],
    refresh_typed_postponed: bool,
    allow_direct_contextual_call: bool,
) -> bool {
    refresh_typed_postponed
        || arguments.iter().any(|argument| match argument {
            SigCallArgumentProbe::Typed(argument) => {
                argument.wrapped_contextual_call
                    || (allow_direct_contextual_call && argument.contextual_call)
            }
            SigCallArgumentProbe::PostponedLambda { .. }
            | SigCallArgumentProbe::PostponedCallableReference { .. } => true,
        })
}

/// Whether a lambda argument for physical parameter `slot` of `candidate` executes eagerly in the
/// caller's frame (`inline` callable, neither `crossinline` nor `noinline`, non-null function type).
pub(crate) fn candidate_parameter_inlined(candidate: &FunctionInfo, slot: usize) -> bool {
    candidate.flags.inline.can_inline()
        && InlineParameterModifier::runs_parameter_in_caller_frame(
            &candidate.call_sig.inline_modifiers,
            slot,
        )
        && candidate
            .value_params()
            .get(slot)
            .is_some_and(|parameter| parameter.is_fun())
}

/// [`functional_parameter_shapes`] of `parameters` beside the eager-inline flag of each, the pair
/// every postponed-argument expectation needs.
pub(crate) fn functional_parameters_and_inlined(
    resolver: &SymbolResolver<'_>,
    selected: &FunctionInfo,
    parameters: impl IntoIterator<Item = Ty>,
) -> (Vec<Ty>, Vec<bool>) {
    let shapes = functional_parameter_shapes(resolver, selected, parameters);
    let inlined = candidate_inlined_parameters(selected, shapes.len());
    (shapes, inlined)
}

/// Per-parameter eager-inline flags for `0..count` value parameters of `candidate`.
pub(crate) fn candidate_inlined_parameters(candidate: &FunctionInfo, count: usize) -> Vec<bool> {
    (0..count)
        .map(|slot| candidate_parameter_inlined(candidate, slot))
        .collect()
}

/// Project the selected callable's parameter types back onto postponed source arguments. An explicit
/// fixed-point refresh also projects callable shapes onto materialized arguments; the evaluator
/// retains which of those arguments were originally postponed. The shared argument mapper owns
/// named/default/trailing-lambda placement; this inversion only preserves the
/// many-source-arguments-to-one-vararg relationship which a parameter-slot vector cannot represent.
/// Positional vararg arguments expect the element type, while named/spread arguments expect the
/// declared array type.
pub(crate) fn postponed_call_expectations_beside(
    arguments: &[SigCallArgumentProbe<'_>],
    parameters: &[Ty],
    call_sig: &CallSig,
    inlined: &[bool],
    trailing_lambda: bool,
    integer_literal_bounds: &IntegerLiteralBounds,
    refresh_typed_postponed: bool,
) -> Option<Box<[SigCallArgumentExpectation]>> {
    let names = probe_argument_names(arguments);
    let sources = (0..arguments.len()).collect::<Vec<_>>();
    let slots = map_call_args(
        &sources,
        Some(&names),
        ParameterSlots::of(call_sig, parameters.len()),
        trailing_lambda,
    )
    .ok()?;
    let mut expectations = SigCallArgumentExpectation::empty(arguments.len());
    for (source, argument) in arguments.iter().enumerate() {
        let contextual_call = matches!(
            argument,
            SigCallArgumentProbe::Typed(argument) if argument.contextual_call
        );
        let postponed_callable = matches!(
            argument,
            SigCallArgumentProbe::PostponedLambda { .. }
                | SigCallArgumentProbe::PostponedCallableReference { .. }
        );
        if !contextual_call && !postponed_callable && !refresh_typed_postponed {
            continue;
        }
        let parameter = slots
            .iter()
            .position(|slot| *slot == Some(source))
            .or(call_sig.vararg_index)?;
        let mut expected = *parameters.get(parameter)?;
        let whole_vararg = call_sig.vararg_index == Some(parameter)
            && match argument {
                SigCallArgumentProbe::Typed(argument) => argument.name.is_some() || argument.spread,
                SigCallArgumentProbe::PostponedLambda { name, spread, .. }
                | SigCallArgumentProbe::PostponedCallableReference { name, spread } => {
                    name.is_some() || *spread
                }
            };
        if call_sig.vararg_index == Some(parameter) && !whole_vararg {
            expected = expected.array_read_elem().unwrap_or(expected);
        }
        let inline_eager = inlined.get(parameter).copied().unwrap_or(false);
        expectations[source] = (contextual_call || expected.non_null().is_fun())
            .then(|| ResolvedTy::new(expected).ok())
            .flatten()
            .map_or_else(SigCallArgumentExpectation::default, |ty| {
                SigCallArgumentExpectation::new(Some(ty), inline_eager)
                    .with_integer_literal_bounds(reference_bounds(argument, integer_literal_bounds))
            });
    }
    Some(expectations)
}

pub(crate) fn postponed_expectations_beside(
    arguments: &[SigCallArgumentProbe<'_>],
    slots: &[Option<usize>],
    parameters: &[Ty],
    inlined: &[bool],
    integer_literal_bounds: &IntegerLiteralBounds,
    refresh_typed_postponed: bool,
) -> Box<[SigCallArgumentExpectation]> {
    let mut expectations = SigCallArgumentExpectation::empty(arguments.len());
    for (slot, source) in slots.iter().enumerate() {
        let Some(source) = *source else {
            continue;
        };
        let contextual_call = matches!(
            arguments.get(source),
            Some(SigCallArgumentProbe::Typed(argument)) if argument.contextual_call
        );
        let postponed_callable = matches!(
            arguments.get(source),
            Some(
                SigCallArgumentProbe::PostponedLambda { .. }
                    | SigCallArgumentProbe::PostponedCallableReference { .. },
            )
        );
        let typed_refresh = refresh_typed_postponed
            && arguments
                .get(source)
                .is_some_and(SigCallArgumentProbe::is_typed);
        if contextual_call || postponed_callable || typed_refresh {
            let inline_eager = inlined.get(slot).copied().unwrap_or(false);
            if let Some(ty) = parameters.get(slot).copied().and_then(|parameter| {
                (contextual_call || parameter.non_null().is_fun())
                    .then(|| ResolvedTy::new(parameter).ok())
                    .flatten()
            }) {
                expectations[source] = SigCallArgumentExpectation::new(Some(ty), inline_eager)
                    .with_integer_literal_bounds(reference_bounds(
                        &arguments[source],
                        integer_literal_bounds,
                    ));
            }
        }
    }
    expectations
}

/// The sibling arguments' integer-literal bounds, which only a postponed callable reference selects
/// against. In `choose(1, ::pick)` the sibling `1` still constrains a candidate parameter mapped
/// against the open formal `T`.
fn reference_bounds(
    argument: &SigCallArgumentProbe<'_>,
    bounds: &IntegerLiteralBounds,
) -> IntegerLiteralBounds {
    match argument {
        SigCallArgumentProbe::PostponedCallableReference { .. } => bounds.clone(),
        _ => IntegerLiteralBounds::EMPTY,
    }
}

/// Normalize selected declaration parameters into the callable shapes used to materialize
/// postponed lambdas and references. Package, top-level, classifier, and receiver expectation
/// paths all consume this operation; none may independently reinterpret SAMs or lambda receiver
/// metadata.
pub(crate) fn functional_parameter_shapes(
    resolver: &SymbolResolver<'_>,
    selected: &FunctionInfo,
    parameters: impl IntoIterator<Item = Ty>,
) -> Vec<Ty> {
    parameters
        .into_iter()
        .enumerate()
        .map(|(parameter_index, parameter)| {
            let expectation = resolver
                .functional_expectation(parameter)
                .unwrap_or(parameter);
            let TyKind::Fun(signature) = expectation.non_null().kind() else {
                return expectation;
            };
            let has_receiver = selected
                .call_sig
                .lambda_receiver_params
                .get(parameter_index)
                .copied()
                .unwrap_or(false);
            let context_count = selected
                .call_sig
                .lambda_context_counts
                .get(parameter_index)
                .copied()
                .unwrap_or(signature.context_count);
            Ty::fun_with_shape(
                signature.params.clone(),
                signature.ret,
                context_count,
                has_receiver || signature.has_receiver,
                signature.suspend,
            )
            .with_function_kind(signature.kind)
        })
        .collect()
}

/// [`postponed_call_expectations_beside`] for a call whose sibling arguments carry no integer literal.
pub(crate) fn postponed_call_expectations(
    arguments: &[SigCallArgumentProbe<'_>],
    parameters: &[Ty],
    call_sig: &CallSig,
    inlined: &[bool],
    trailing_lambda: bool,
    refresh_typed_postponed: bool,
) -> Option<Box<[SigCallArgumentExpectation]>> {
    postponed_call_expectations_beside(
        arguments,
        parameters,
        call_sig,
        inlined,
        trailing_lambda,
        IntegerLiteralBounds::empty(),
        refresh_typed_postponed,
    )
}

/// [`postponed_expectations_beside`] for a call whose sibling arguments carry no integer literal.
pub(crate) fn postponed_expectations(
    arguments: &[SigCallArgumentProbe<'_>],
    slots: &[Option<usize>],
    parameters: &[Ty],
    inlined: &[bool],
    refresh_typed_postponed: bool,
) -> Box<[SigCallArgumentExpectation]> {
    postponed_expectations_beside(
        arguments,
        slots,
        parameters,
        inlined,
        IntegerLiteralBounds::empty(),
        refresh_typed_postponed,
    )
}

#[cfg(test)]
mod tests {
    use super::call_expectation_lookup_required;
    use crate::fir::{OriginId, ResolvedSigCallArgument, ResolvedTy, SigCallArgumentProbe};
    use crate::types::Ty;

    fn typed(
        contextual_call: bool,
        wrapped_contextual_call: bool,
    ) -> SigCallArgumentProbe<'static> {
        SigCallArgumentProbe::Typed(ResolvedSigCallArgument {
            ty: ResolvedTy::new(Ty::Int).expect("Int is publishable"),
            origin: OriginId::from_raw(1),
            name: None,
            spread: false,
            integer_literal: None,
            lambda: false,
            trailing_lambda: false,
            contextual_call,
            wrapped_contextual_call,
        })
    }

    #[test]
    fn ordinary_typed_arguments_keep_expectation_lookup_one_shot() {
        assert!(!call_expectation_lookup_required(
            &[typed(false, false)],
            false,
            false,
        ));
        assert!(call_expectation_lookup_required(
            &[typed(false, false)],
            true,
            false,
        ));
    }

    #[test]
    fn direct_contextual_calls_retain_the_enclosing_call_shape_boundary() {
        assert!(!call_expectation_lookup_required(
            &[typed(true, false)],
            false,
            false,
        ));
        assert!(call_expectation_lookup_required(
            &[typed(true, false)],
            false,
            true,
        ));
    }

    #[test]
    fn a_wrapped_contextual_call_requests_an_unqualified_selected_parameter() {
        assert!(call_expectation_lookup_required(
            &[typed(true, true)],
            false,
            false,
        ));
    }
}
