//! Inverting a call's argument-to-slot mapping.
//!
//! Kotlin's named/default/vararg/trailing-lambda mapping assigns written arguments to declaration
//! slots. Inference and commitment read the inverse: the slot each written argument fills, and
//! whether a vararg argument passes the whole array.

use super::*;

pub(super) fn call_argument_parameter_indices(
    argument_count: usize,
    parameter_count: usize,
    names: Option<&[Option<String>]>,
    trailing_lambda: bool,
    sig: &CallSig,
) -> Option<Vec<usize>> {
    call_argument_parameter_indices_result(
        argument_count,
        parameter_count,
        names,
        trailing_lambda,
        sig,
    )
    .ok()
}

pub(super) fn call_argument_parameter_indices_result(
    argument_count: usize,
    parameter_count: usize,
    names: Option<&[Option<String>]>,
    trailing_lambda: bool,
    sig: &CallSig,
) -> Result<Vec<usize>, CallArgMappingFailure> {
    // Map stable source indices rather than expression/type values. Expressions may be repeated
    // syntactically and partial types deliberately contain several identical `None` entries for
    // postponed lambdas; indices make the inversion unambiguous for every call origin.
    let arguments = (0..argument_count).collect::<Vec<_>>();
    let slots = crate::libraries::map_call_sig_args(
        &arguments,
        names,
        parameter_count,
        sig,
        trailing_lambda,
    )?;
    let indices = arguments
        .into_iter()
        .map(|argument| {
            slots
                .iter()
                .position(|slot| *slot == Some(argument))
                .or(sig.vararg_index)
                .expect("successful argument mapping must assign every argument")
        })
        .collect::<Vec<_>>();
    Ok(indices)
}

pub(super) fn named_whole_array_varargs(
    argument_map: &[usize],
    names: Option<&[Option<String>]>,
    sig: &CallSig,
) -> Vec<bool> {
    argument_map
        .iter()
        .enumerate()
        .map(|(argument, &parameter)| {
            sig.vararg_index == Some(parameter)
                && names
                    .and_then(|names| names.get(argument))
                    .is_some_and(Option::is_some)
        })
        .collect()
}

/// Whether the written argument fills a vararg parameter element by element. A spread or a named
/// argument passes the whole array instead.
pub(super) fn is_packed_vararg_argument(
    vararg_index: Option<usize>,
    parameter: usize,
    names: Option<&[Option<String>]>,
    argument: usize,
    spread: bool,
) -> bool {
    let named = names
        .and_then(|names| names.get(argument))
        .is_some_and(Option::is_some);
    vararg_index == Some(parameter) && !named && !spread
}

/// A vararg is declared as the array, but each argument packed into it has the element type, which
/// is the shape a lambda or callable reference there takes.
pub(super) fn packed_vararg_element(declared: Ty, packed: bool) -> Ty {
    if packed {
        declared.array_read_elem().unwrap_or(declared)
    } else {
        declared
    }
}

impl Checker<'_> {
    /// Contextually type the arguments of the sole concrete callable on a lexical tower rung.
    ///
    /// This is still applicability checking, not selection by syntax: the caller uses it only when
    /// the rung contains one candidate, and the ordinary scorer may reject the resulting types. An
    /// open callee-owned formal cannot provide a concrete expectation, so such signatures decline
    /// this path and retain the neutral argument probe.
    pub(super) fn concrete_lexical_candidate_arg_tys(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        arg_names: Option<&[Option<String>]>,
        signature: &Signature,
    ) -> Option<Vec<Ty>> {
        let context_count = signature.context_count.min(signature.params.len());
        let parameter_indices = (context_count..signature.params.len()).collect::<Vec<_>>();
        let call_sig = signature.call_sig().select_parameters(&parameter_indices);
        let argument_map = call_argument_parameter_indices(
            args.len(),
            parameter_indices.len(),
            arg_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            &call_sig,
        )?;
        let mut types = Vec::with_capacity(args.len());
        for (source, (&argument, &parameter)) in args.iter().zip(&argument_map).enumerate() {
            let declared = *signature.params.get(context_count + parameter)?;
            let packed = is_packed_vararg_argument(
                call_sig.vararg_index,
                parameter,
                arg_names,
                source,
                self.file.is_spread_arg(argument),
            );
            let expected = packed_vararg_element(declared, packed);
            if !Self::type_is_lexically_fixed(scope, expected) {
                return None;
            }
            types.push(self.expr_result(scope, argument, Some(expected), true));
        }
        Some(types)
    }
}
