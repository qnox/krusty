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

    /// The constructors a `this(...)` delegation of the secondary constructor `secondary` selects
    /// among, with their indices in `candidates`. A constructor never delegates to itself, so the
    /// delegating constructor is left out of the selection.
    pub(super) fn delegation_selectable(
        candidates: &[CtorDelegationCandidate],
        secondary: usize,
    ) -> (Vec<usize>, Vec<CtorDelegationCandidate>) {
        candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| !is_delegating_constructor(candidate, secondary))
            .map(|(index, candidate)| (index, candidate.clone()))
            .unzip()
    }

    /// The rejections a failed delegation reports: the selection's own, re-indexed to `candidates`,
    /// with the delegating constructor assessed once, on its own, at its place in candidate order.
    /// `selection` is the indices [`Self::delegation_selectable`] returned and the selection's
    /// rejections, which index the selected-among list.
    pub(super) fn delegation_rejections(
        &mut self,
        scope: &CheckerScope<'_>,
        arguments: &CtorDelegationCall,
        candidates: &[CtorDelegationCandidate],
        secondary: usize,
        selection: (&[usize], Vec<ConstructorCandidateRejection>),
    ) -> Vec<ConstructorCandidateRejection> {
        let (selectable_indices, mut rejected) = selection;
        for rejection in &mut rejected {
            rejection.candidate_index = selectable_indices[rejection.candidate_index];
        }
        let Some(delegating) = candidates
            .iter()
            .position(|candidate| is_delegating_constructor(candidate, secondary))
        else {
            return rejected;
        };
        let mut rejection = ConstructorCandidateRejection::new(delegating);
        if self
            .match_ctor_delegation_candidate(
                scope,
                arguments,
                &candidates[delegating],
                &mut rejection,
            )
            .is_none()
        {
            let at = rejected
                .iter()
                .position(|other| other.candidate_index > delegating)
                .unwrap_or(rejected.len());
            rejected.insert(at, rejection);
        }
        rejected
    }

    /// Report why `this(...)` or `super(...)` reached no constructor: the type mismatches of the
    /// candidates whose arguments mapped, through the report every call shares; else the mapping
    /// failure every candidate agrees on; else a plain "no matching target constructor".
    pub(super) fn report_delegation_failure(
        &mut self,
        scope: &CheckerScope<'_>,
        site: DelegationFailureSite<'_>,
        arguments: &CtorDelegationCall,
        candidates: &[CtorDelegationCandidate],
        rejected: &[ConstructorCandidateRejection],
    ) {
        let DelegationFailureSite {
            span,
            keyword,
            class_name,
            label,
            argument_names,
        } = site;
        let keyword = if keyword == Span::new(0, 0) {
            span
        } else {
            keyword
        };
        let mismatched = rejected
            .iter()
            .filter_map(|rejection| {
                let candidate = candidates.get(rejection.candidate_index)?;
                self.rejected_constructor_candidate(
                    arguments.args.len(),
                    Self::constructor_candidate_display(class_name, candidate),
                    rejection,
                    false,
                )
            })
            .collect::<Vec<_>>();
        if self.report_rejected_candidates(scope, keyword, &arguments.args, mismatched)
            || self.report_delegation_mapping_error(
                keyword,
                class_name,
                arguments,
                argument_names,
                candidates,
            )
        {
            return;
        }
        self.diags.error(
            span,
            format!("krusty: {label}(...) has no matching target constructor"),
        );
    }
}

/// Where a failed delegation is reported and how it is worded.
pub(super) struct DelegationFailureSite<'a> {
    /// The whole constructor, for a failure no keyword can carry.
    pub(super) span: Span,
    /// The written `this`/`super` keyword; empty when the delegation is implicit.
    pub(super) keyword: Span,
    pub(super) class_name: &'a str,
    pub(super) label: &'a str,
    /// Each argument's `name =` label, parallel to the arguments; empty when none is named.
    pub(super) argument_names: &'a [Option<Span>],
}

fn is_delegating_constructor(candidate: &CtorDelegationCandidate, secondary: usize) -> bool {
    matches!(
        candidate.target,
        ResolvedCtorDelegationTarget::ThisSecondary { index, .. } if index == secondary
    )
}
