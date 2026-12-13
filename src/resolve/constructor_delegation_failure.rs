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
}
