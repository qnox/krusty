//! Argument mapping failures retained for the candidates in a rejected call family.

use super::super::*;

pub(super) fn rejected_argument_mappings(
    candidates: &[crate::libraries::FunctionInfo],
    args: &[ExprId],
    argument_names: Option<&[Option<String>]>,
    trailing_lambda: bool,
) -> Vec<(CallArgMappingFailure, usize)> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let context_count = candidate
                .context_count
                .min(candidate.semantic_params().len());
            let signature = candidate.call_sig.suffix(context_count);
            map_call_sig_args_with_trailing(
                args,
                argument_names,
                candidate.value_params().len(),
                &signature,
                trailing_lambda,
            )
            .err()
            .map(|failure| (failure, index))
        })
        .collect()
}

impl Checker<'_> {
    /// Report argument mapping failures in the selected receiver-call family.
    pub(in crate::resolve) fn report_inapplicable_member_mapping_error(
        &mut self,
        call: ExprId,
        name: &str,
        args: &[ExprId],
        candidates: &[crate::libraries::FunctionInfo],
    ) -> bool {
        if candidates.is_empty() {
            return false;
        }
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let mut failures =
            rejected_argument_mappings(candidates, args, argument_names, trailing_lambda);
        if failures.len() != candidates.len() {
            return false;
        }
        let first = &failures[0].0;
        if failures
            .iter()
            .any(|(failure, _)| failure.errors != first.errors)
        {
            self.report_competing_argument_mappings(call, name, candidates, &failures);
            return true;
        }
        let different_placements = failures
            .iter()
            .any(|(failure, _)| failure.placed != first.placed);
        let (failure, index) = failures.swap_remove(0);
        let candidate = &candidates[index];
        // A missing-argument diagnostic names the missing declaration parameter. Java bytecode may
        // expose the arity without exposing source parameter names; in that case kotlinc reports the
        // candidate as inapplicable instead of inventing a name. Other mapping failures remain exact
        // because their diagnostics refer to source arguments, not unavailable declaration text.
        if failure
            .errors
            .iter()
            .any(|error| matches!(error, CallArgMappingError::MissingRequired { .. }))
            && candidate.call_sig.param_names.len() != candidate.semantic_params().len()
        {
            return false;
        }
        if different_placements {
            // The candidates agree on which arguments failed and disagree on their mapping.
            // Report the rejected declarations at the callee and the shared errors once.
            let site = self.call_mapping_site(call, args);
            self.diags.error_named(
                site.callee_name,
                crate::diag::names::NONE_APPLICABLE,
                Self::render_member_candidates(
                    "None of the following candidates is applicable:",
                    Self::ordered_distinct_candidate_displays(
                        candidates
                            .iter()
                            .map(|candidate| self.mapping_candidate_display(name, candidate)),
                    ),
                ),
            );
            self.report_argument_mapping_errors(
                &site,
                args,
                failure,
                shared_member_mapping_finding,
            );
            return true;
        }
        self.report_callable_arg_mapping_error(
            call,
            args,
            DiagnosticFunction {
                name,
                params: &candidate.semantic_params(),
                param_names: &candidate.call_sig.param_names,
                param_defaults: &candidate.call_sig.param_defaults,
                required: candidate.call_sig.required,
                vararg_index: candidate.call_sig.vararg_index,
                context_count: candidate.context_count,
                ret: candidate.callable.ret,
                source_display: self.module_source_display(candidate, candidate.callable.ret),
            },
            failure,
        );
        true
    }

    /// No candidate can map the arguments and there is no shared argument diagnostic. Preserve
    /// each rejected declaration's own mapping problems in candidate order.
    pub(super) fn report_competing_argument_mappings(
        &mut self,
        call: ExprId,
        name: &str,
        candidates: &[crate::libraries::FunctionInfo],
        failures: &[(CallArgMappingFailure, usize)],
    ) {
        let mut message = String::from("None of the following candidates is applicable:");
        for (failure, index) in failures.iter().take(MAX_OVERLOAD_DIAGNOSTIC_CANDIDATES) {
            let candidate = &candidates[*index];
            let display = self.mapping_candidate_display(name, candidate);
            let mut detail = format!("\n\n{display}:");
            for error in &failure.errors {
                use std::fmt::Write as _;
                let mut reason = match error {
                    CallArgMappingError::TooManyArguments { .. } => {
                        format!("Too many arguments for '{display}'.")
                    }
                    _ => error.finding().message,
                };
                if let Some(first) = reason.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                write!(detail, "\n  {reason}").expect("write to string");
                if message.len().saturating_add(detail.len()) > MAX_OVERLOAD_DIAGNOSTIC_BYTES {
                    break;
                }
            }
            if message.len().saturating_add(detail.len()) > MAX_OVERLOAD_DIAGNOSTIC_BYTES {
                break;
            }
            message.push_str(&detail);
        }
        self.diags.error_named(
            self.call_callee_name_span(call),
            crate::diag::names::NONE_APPLICABLE,
            message,
        );
    }

    fn mapping_candidate_display(
        &self,
        name: &str,
        candidate: &crate::libraries::FunctionInfo,
    ) -> String {
        candidate
            .constructor
            .is_none()
            .then(|| self.module_source_display(candidate, candidate.callable.ret))
            .flatten()
            .unwrap_or_else(|| Self::callable_candidate_display(name, candidate))
    }
}

fn shared_member_mapping_finding(error: &CallArgMappingError) -> crate::diag::Finding {
    use crate::diag::names;
    match error {
        CallArgMappingError::AlreadyPassed { .. } => crate::diag::NamedMessage {
            name: names::ARGUMENT_PASSED_TWICE,
            message: "Argument already passed for this parameter.".to_owned(),
        }
        .into(),
        CallArgMappingError::NoParameterNamed { name, .. } => crate::diag::NamedMessage {
            name: names::NAMED_PARAMETER_NOT_FOUND,
            message: format!("No parameter with name '{name}' found."),
        }
        .into(),
        _ => error.finding(),
    }
}
