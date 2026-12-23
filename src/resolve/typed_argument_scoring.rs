//! Applicability of a member-extension candidate to arguments that are already typed values.
//!
//! The delegate-convention lookup and the signature stage hold argument types, not expressions.
//! Both judge a candidate by the one rule every other lookup uses, [`CallArgKind::fits_parameter`]:
//! each argument must fit the parameter it maps to (a vararg's element unless the argument is
//! spread). Which applicable candidate wins is decided later by declaration specificity, so the
//! score carries no per-argument fit rank of its own.

use super::*;
use crate::symbol_resolver::CallArgKind;

pub(super) fn score_typed_arguments(
    lib: &dyn crate::libraries::SemanticPlatform,
    source: &dyn SymbolSource,
    kinds: &[CallArgKind],
    params: &[Ty],
    call_sig: &CallSig,
    slots: ArgSlots<'_>,
) -> Option<CallCandidateScore> {
    let parameter_by_argument = call_argument_parameter_indices(
        slots.args.len(),
        params.len(),
        slots.arg_names,
        slots.trailing_lambda,
        call_sig,
    )?;
    for (argument, parameter) in parameter_by_argument.into_iter().enumerate() {
        let kind = kinds.get(argument)?;
        let declared = *params.get(parameter)?;
        let expected = if call_sig.vararg_index == Some(parameter) && !kind.is_spread() {
            declared.array_read_elem().unwrap_or(declared)
        } else {
            declared
        };
        if !kind.fits_parameter(lib, source, expected) {
            return None;
        }
    }
    let mapped = map_call_sig_args_with_trailing(
        slots.args,
        slots.arg_names,
        params.len(),
        call_sig,
        slots.trailing_lambda,
    )
    .ok()?;
    Some(CallCandidateScore::fitting((
        0,
        std::cmp::Reverse(mapped.iter().filter(|slot| slot.is_none()).count()),
        !call_sig.vararg,
    )))
}
