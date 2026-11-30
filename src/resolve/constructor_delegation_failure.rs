//! Why a `this(...)` or `super(...)` delegation reached no constructor, when its arguments map onto
//! none of the candidates: kotlinc reports the mapping failure like any call's.

use super::argument_mapping_site::ArgumentMappingSite;
use super::*;

impl Checker<'_> {
    /// Report the argument-mapping failure every delegation candidate agrees on, at the delegation's
    /// keyword and arguments. Returns whether anything was reported.
    pub(super) fn report_delegation_mapping_error(
        &mut self,
        keyword: Span,
        class_name: &str,
        arguments: &CtorDelegationCall,
        argument_names: &[Option<Span>],
        candidates: &[CtorDelegationCandidate],
    ) -> bool {
        let site = ArgumentMappingSite {
            callee_name: keyword,
            argument_list: arguments
                .args
                .first()
                .map_or(keyword, |argument| self.span(*argument)),
            argument_names: argument_names.to_vec(),
        };
        let target_name = match candidates.first().map(|candidate| &candidate.target) {
            Some(ResolvedCtorDelegationTarget::Super { owner, .. }) => {
                owner.nested_segment_ref().to_string()
            }
            _ => class_name.to_string(),
        };
        self.report_source_constructor_mapping_error(
            &site,
            &arguments.args,
            arguments,
            candidates,
            &target_name,
            arguments.trailing_lambda,
        )
    }

    /// Report the type mismatches of the delegation candidates whose arguments all mapped, as a
    /// call's are: one such candidate reports each mismatch at its argument, several are listed
    /// under "none of the following candidates is applicable:". A candidate whose arguments did
    /// not map is not among them. Returns whether anything was reported.
    pub(super) fn report_delegation_type_mismatches(
        &mut self,
        scope: &CheckerScope<'_>,
        keyword: Span,
        class_name: &str,
        arguments: &CtorDelegationCall,
        candidates: &[CtorDelegationCandidate],
        rejected: &[ConstructorCandidateRejection],
    ) -> bool {
        let mapped = rejected
            .iter()
            .filter(|rejection| {
                rejection
                    .mapped_mismatches
                    .iter()
                    .any(|mismatch| self.rejected_argument_reason(mismatch).is_some())
            })
            .collect::<Vec<_>>();
        let [first, rest @ ..] = mapped.as_slice() else {
            return false;
        };
        if rest.is_empty() {
            let Some(candidate) = candidates.get(first.candidate_index) else {
                return false;
            };
            return self.report_single_constructor_argument_mismatches(
                scope,
                arguments,
                std::slice::from_ref(candidate),
                std::slice::from_ref(*first),
            );
        }
        let mut message = String::from(INAPPLICABLE_OVERLOAD_PREFIX);
        for rejection in mapped {
            let Some(candidate) = candidates.get(rejection.candidate_index) else {
                continue;
            };
            message.push_str(&format!(
                "\n\n{}:",
                Self::constructor_candidate_display(class_name, candidate)
            ));
            for mismatch in &rejection.mapped_mismatches {
                if let Some(reason) = self.rejected_argument_reason(mismatch) {
                    message.push_str("\n  ");
                    message.push_str(&reason.message);
                }
            }
        }
        self.diags.error(keyword, message);
        true
    }
}
