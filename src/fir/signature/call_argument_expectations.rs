//! The expectation an enclosing call's selected parameters give its argument probes. These are
//! facts of the argument list and the selected parameter types alone, so they live with the probe
//! rather than with the provider that happens to select the callable.

use super::{CallArgumentExpectation, IntegerLiteralBounds, SigCallArgumentProbe};
use crate::types::Ty;

impl SigCallArgumentProbe<'_> {
    /// Whether this argument is written `name = value` or spread with `*`.
    pub fn is_named_or_spread(&self) -> bool {
        match self {
            SigCallArgumentProbe::Typed(argument) => argument.name.is_some() || argument.spread,
            SigCallArgumentProbe::PostponedLambda { name, spread, .. }
            | SigCallArgumentProbe::PostponedCallableReference { name, spread, .. } => {
                name.is_some() || *spread
            }
        }
    }
}

/// The name each probed source argument carries, in source order.
pub fn probe_argument_names(arguments: &[SigCallArgumentProbe<'_>]) -> Vec<Option<String>> {
    arguments
        .iter()
        .map(|argument| argument.name().map(str::to_owned))
        .collect()
}

/// Project the selected callable's parameter types back onto postponed source arguments. An
/// explicit fixed-point refresh also projects callable shapes onto materialized arguments; the
/// evaluator retains which of those arguments were originally postponed. The shared argument
/// mapper owns named/default/trailing-lambda placement; this inversion only preserves the
/// many-source-arguments-to-one-vararg relationship which a parameter-slot vector cannot
/// represent. Positional vararg arguments expect the element type, while named/spread arguments
/// expect the declared array type.
pub fn postponed_expectations(
    arguments: &[SigCallArgumentProbe<'_>],
    slots: &[Option<usize>],
    parameters: &[Ty],
    integer_literal_bounds: &IntegerLiteralBounds,
    refresh_typed_postponed: bool,
) -> Box<[Option<CallArgumentExpectation>]> {
    let mut expectations = vec![None; arguments.len()];
    for (slot, source) in slots.iter().enumerate() {
        let Some(source) = *source else {
            continue;
        };
        let Some(&parameter) = parameters.get(slot) else {
            continue;
        };
        expectations[source] = arguments[source].call_argument_expectation(
            parameter,
            integer_literal_bounds,
            refresh_typed_postponed,
        );
    }
    expectations.into_boxed_slice()
}

/// The expectations of a call whose arguments map onto `parameters` through `call_sig`. A
/// positional vararg argument expects the element type, a named or spread one the array type.
/// `None` when the arguments do not map onto the parameters.
pub fn postponed_call_expectations(
    arguments: &[SigCallArgumentProbe<'_>],
    parameters: &[Ty],
    call_sig: &crate::libraries::CallSig,
    trailing_lambda: bool,
    integer_literal_bounds: &IntegerLiteralBounds,
    refresh_typed_postponed: bool,
) -> Option<Box<[Option<CallArgumentExpectation>]>> {
    let names = probe_argument_names(arguments);
    let sources = (0..arguments.len()).collect::<Vec<_>>();
    let slots = crate::libraries::map_call_args(
        &sources,
        Some(&names),
        crate::libraries::ParameterSlots::of(call_sig, parameters.len()),
        trailing_lambda,
    )
    .ok()?;
    let mut expectations = vec![None; arguments.len()];
    for (source, argument) in arguments.iter().enumerate() {
        let parameter = slots
            .iter()
            .position(|slot| *slot == Some(source))
            .or(call_sig.vararg_index)?;
        let mut expected = *parameters.get(parameter)?;
        let whole_vararg =
            call_sig.vararg_index == Some(parameter) && argument.is_named_or_spread();
        if call_sig.vararg_index == Some(parameter) && !whole_vararg {
            expected = expected.array_read_elem().unwrap_or(expected);
        }
        expectations[source] = argument.call_argument_expectation(
            expected,
            integer_literal_bounds,
            refresh_typed_postponed,
        );
    }
    Some(expectations.into_boxed_slice())
}

/// The expectations an invoked function value of type `callee` gives its arguments: each
/// parameter's own function shape, read through `callable_shape` (a classifier that is callable
/// answers its function type). The arguments are positional; a function value's leading context
/// and receiver parameters may be left out. `None` when they do not fit the parameters.
pub fn function_value_call_expectations(
    callee: &crate::types::FnSig,
    arguments: &[SigCallArgumentProbe<'_>],
    callable_shape: impl Fn(Ty) -> Option<Ty>,
) -> Option<Box<[Option<CallArgumentExpectation>]>> {
    if arguments
        .iter()
        .any(SigCallArgumentProbe::is_named_or_spread)
    {
        return None;
    }
    let implicit_prefix = callee
        .context_count
        .saturating_add(usize::from(callee.has_receiver))
        .min(callee.params.len());
    let parameters = if callee.params.len() == arguments.len() {
        &callee.params[..]
    } else if callee.params.len() - implicit_prefix == arguments.len() {
        &callee.params[implicit_prefix..]
    } else {
        return None;
    };
    parameters
        .iter()
        .map(|parameter| {
            callable_shape(parameter.non_null())
                .map(super::ResolvedTy::new)
                .transpose()
                .map(|expectation| expectation.map(CallArgumentExpectation::plain))
                .ok()
        })
        .collect::<Option<Vec<_>>>()
        .map(Vec::into_boxed_slice)
}
