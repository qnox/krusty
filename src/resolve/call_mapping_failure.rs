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
        let Some((failure, candidate)) = take_unanimous_mapping_error(&mut failures) else {
            return false;
        };
        let declaration = self.mapping_candidate_display(&candidate.callable.name, &candidate);
        self.report_call_arg_mapping_error(call, args, failure, Some(&declaration));
        self.diags.sort_source_order_from(reported_from);
        true
    }

    pub(super) fn report_call_arg_mapping_error(
        &mut self,
        call: ExprId,
        args: &[ExprId],
        failure: CallArgMappingFailure,
        callee: Option<&str>,
    ) {
        crate::trace_compiler!(
            "resolve",
            "argument mapping failure call={call:?} expression={:?} errors={:?}",
            self.file.expr(call),
            failure.errors,
        );
        let site = self.call_mapping_site(call, args);
        self.report_argument_mapping_errors(&site, args, failure, |error| error.finding(callee));
    }
}
