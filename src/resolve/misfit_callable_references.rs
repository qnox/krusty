//! Callable references whose every function candidate rejects the expected function shape.
//!
//! kotlinc still resolves such a reference, and where the reference stands decides how the
//! failure reads. As a call's value argument the reference is postponed into that call, so its
//! candidates are reported: one as `inapplicable candidate(s)`, several as `none of the following
//! candidates is applicable` with each candidate's own reason. Anywhere else the expected type only
//! checks the reference after resolution: the nearest tower level with candidates decides, a
//! single candidate gives the reference its reflection type (`KFunction3<B, Int, Int, String>`)
//! for the enclosing initializer, return or assignment check, and several are listed.

use super::*;

/// The function candidates a callable reference names, in kotlinc's tower order: the receiver's
/// members, then its extensions, each level in declaration order.
pub(super) struct ReferenceCandidateLevels {
    members: Vec<crate::libraries::FunctionInfo>,
    extensions: Vec<crate::libraries::FunctionInfo>,
}

impl ReferenceCandidateLevels {
    /// The levels of `candidates`, or `None` when a property shares the name: a property
    /// candidate is not a function shape this rule describes.
    pub(super) fn of(candidates: &CallableRefCandidates) -> Option<Self> {
        if candidates.property.is_some() || candidates.extension_property.is_some() {
            return None;
        }
        let (members, extensions) = candidates
            .overloads
            .iter()
            .cloned()
            .partition::<Vec<_>, _>(|candidate| candidate.kind == crate::libraries::FnKind::Member);
        let levels = Self {
            members,
            extensions,
        };
        (!levels.members.is_empty() || !levels.extensions.is_empty()).then_some(levels)
    }

    fn nearest(&self) -> &[crate::libraries::FunctionInfo] {
        if self.members.is_empty() {
            &self.extensions
        } else {
            &self.members
        }
    }

    fn all(&self) -> impl Iterator<Item = &crate::libraries::FunctionInfo> {
        self.members.iter().chain(&self.extensions)
    }
}

/// How a misfit reference's failure is reported once its position is known.
pub(super) enum MisfitReference {
    /// The diagnostic is reported; the reference is an error.
    Reported,
    /// The reference resolves to its only nearest candidate without the expectation and takes
    /// that candidate's reflection type, so the enclosing check reports the mismatch.
    Natural,
}

impl Checker<'_> {
    /// Report the misfit reference `expression` to `name` over `levels`, or leave it to the
    /// enclosing check when it resolves to its only nearest candidate.
    pub(super) fn report_misfit_callable_reference(
        &mut self,
        expression: ExprId,
        name: &str,
        levels: &ReferenceCandidateLevels,
    ) -> MisfitReference {
        let message = if self.is_call_value_argument(expression) {
            let displays = levels
                .all()
                .map(|candidate| self.member_candidate_display(name, candidate))
                .collect::<Vec<_>>();
            match displays.as_slice() {
                [display] => crate::diagnostic_wording::inapplicable_candidate(display).into(),
                displays => {
                    let reasons = displays
                        .iter()
                        .map(|display| {
                            format!("{display}:\n  Inapplicable candidate(s): {display}")
                        })
                        .collect::<Vec<_>>();
                    crate::diag::Finding::from(format!(
                        "{INAPPLICABLE_OVERLOAD_PREFIX}\n\n{}",
                        reasons.join("\n\n")
                    ))
                }
            }
        } else {
            match levels.nearest() {
                [_] => return MisfitReference::Natural,
                candidates => {
                    let displays = candidates
                        .iter()
                        .map(|candidate| self.member_candidate_display(name, candidate))
                        .collect::<Vec<_>>();
                    crate::diag::Finding::from(format!(
                        "{INAPPLICABLE_OVERLOAD_PREFIX}\n\n{}",
                        displays.join("\n")
                    ))
                }
            }
        };
        if self.silent_error_exprs.insert(expression) {
            self.diags
                .report_finding(self.member_name_span(expression, name), message);
        }
        MisfitReference::Reported
    }
}

impl Checker<'_> {
    /// A bound reference no rung accepted under the expected function shape still resolves, to
    /// the natural type of its nearest candidate, and the enclosing check reports the mismatch.
    /// The rungs are the ones that just rejected the expectation, selected again without it.
    /// `Some(Ty::Error)` is a reported failure.
    pub(super) fn recover_bound_misfit_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expects_function: bool,
        site: &BoundReferenceSite<'_>,
    ) -> Option<Ty> {
        if !expects_function {
            return None;
        }
        if let Some(levels) = ReferenceCandidateLevels::of(site.extension_candidates) {
            if let MisfitReference::Reported =
                self.report_misfit_callable_reference(expression, site.name, &levels)
            {
                return Some(Ty::Error);
            }
        }
        let ty = self.resolve_bound_reference_rungs(scope, expression, None, site)?;
        self.misfit_callable_references.insert(expression);
        Some(ty)
    }
}
