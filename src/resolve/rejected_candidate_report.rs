//! The report for a call whose candidates all failed on an argument's type: the declarations whose
//! arguments mapped, narrowed to the most specific ones. One such candidate reports each
//! mismatched argument; several are listed together. Lexical function values and constructor
//! delegations share it.

use super::lexical_value_invoke::RejectedInvokeCandidate;
use super::*;

impl Checker<'_> {
    /// Report `candidates`, the type-inapplicable declarations of a call with `arguments`, at
    /// `span` when there are several. Returns whether anything was reported; no candidate, or a lone function
    /// value's invoke owns its own argument checks and reports nothing here.
    pub(super) fn report_rejected_candidates(
        &mut self,
        scope: &CheckerScope<'_>,
        span: Span,
        arguments: &[ExprId],
        mut candidates: Vec<RejectedInvokeCandidate>,
    ) -> bool {
        if candidates.is_empty() {
            return false;
        }
        crate::symbol_resolver::retain_most_specific_declarations(
            &self.fed_source(),
            None,
            &mut candidates,
            |candidate| {
                (
                    None,
                    candidate.declared_arguments.as_slice(),
                    candidate.generic,
                    None,
                )
            },
        );
        if let [candidate] = candidates.as_slice() {
            if candidate.invoke {
                // The existing invoke commitment owns its contextual argument checks and spans.
                return false;
            }
            for mismatch in &candidate.mismatches {
                let argument = arguments[mismatch.source_argument];
                // A call argument whose own type parameters the parameter leaves uninferred
                // reports that first, and renders them as uninferred in the mismatch.
                if self.report_uninferred_call_argument(
                    scope,
                    argument,
                    mismatch.expected,
                    mismatch.actual,
                ) {
                    continue;
                }
                self.report_assignability_error(
                    mismatch.expected,
                    self.suspend_converted_argument(mismatch.expected, mismatch.actual),
                    self.span(argument),
                    "argument",
                );
            }
        } else {
            let mut message = String::from(INAPPLICABLE_OVERLOAD_PREFIX);
            for candidate in &candidates {
                message.push_str(&format!("\n\n{}:", candidate.display));
                for mismatch in &candidate.mismatches {
                    let reason = self
                        .rejected_argument_reason(mismatch)
                        .expect("an assessed type mismatch has a diagnostic reason");
                    message.push_str("\n  ");
                    message.push_str(&reason.message);
                }
            }
            self.diags.error(span, message);
        }
        true
    }
}
