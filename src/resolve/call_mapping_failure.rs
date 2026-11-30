//! A call whose arguments map onto no candidate reports that mapping failure.

use super::*;

impl Checker<'_> {
    /// Report the mapping failure every rejected static candidate agrees on, as a member call
    /// does, rather than leave the call an unresolved static. `candidates` carries the explicit
    /// type arguments and the rejected declarations; `reported_from` is the first diagnostic
    /// this call produced, so its errors stay in source order. Returns whether one was reported.
    pub(super) fn report_static_call_mapping_failure(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        candidates: (&[Ty], &[crate::libraries::FunctionInfo]),
        reported_from: usize,
    ) -> bool {
        let (type_args, overloads) = candidates;
        let Some(mut failures) =
            self.callable_mapping_failures(scope, call, args, type_args, overloads)
        else {
            return false;
        };
        let Some((failure, _)) = take_unanimous_mapping_error(&mut failures) else {
            return false;
        };
        self.report_call_arg_mapping_error(call, args, failure);
        self.diags.sort_source_order_from(reported_from);
        true
    }

    pub(super) fn report_call_arg_mapping_error(
        &mut self,
        call: ExprId,
        args: &[ExprId],
        failure: CallArgMappingFailure,
    ) {
        crate::trace_compiler!(
            "resolve",
            "argument mapping failure call={call:?} expression={:?} errors={:?}",
            self.file.expr(call),
            failure.errors,
        );
        // kotlinc lists one call's mapping errors in source order; where they share a position,
        // in the order mapping found them.
        let reported_from = self.diags.diags.len();
        for error in failure.errors {
            let finding = error.finding();
            let compiler_span = match &error {
                CallArgMappingError::NoParameterNamed { argument, .. }
                | CallArgMappingError::NamedArgumentNotAllowed { argument }
                | CallArgMappingError::AlreadyPassed { argument } => self
                    .call_argument_name_span(call, *argument)
                    .unwrap_or_else(|| self.call_argument_list_span(call, args)),
                CallArgMappingError::PositionalAfterNamed { argument }
                | CallArgMappingError::TooManyArguments { argument, .. }
                | CallArgMappingError::TrailingLambdaOnVararg { argument } => args
                    .get(*argument)
                    .map(|argument| self.span(*argument))
                    .unwrap_or_else(|| self.call_argument_list_span(call, args)),
                CallArgMappingError::MissingRequired { .. } => self.call_callee_name_span(call),
            };
            if error.highlights_callee() {
                self.diags.error_with_editor_span(
                    compiler_span,
                    self.call_callee_name_span(call),
                    finding,
                );
            } else {
                self.diags.report_finding(compiler_span, finding);
            }
        }
        self.diags.sort_source_order_from(reported_from);
    }
}
