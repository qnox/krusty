//! Whether one candidate of a call's selection accepts the call, and when it does not, why.
//!
//! kotlinc's tower collects the candidates of each level together with their applicability. The
//! walk stops at the first level with a successful candidate; when no level has one, the best
//! group of rejected candidates across the whole tower gives the failure, the earliest level
//! winning among equals. Every selection path states a candidate's standing in this one shape so
//! the stop rule and the ranking exist once, in [`Tower`].
//!
//! The candidate and rank types are parameters while the selection paths migrate. The end state is
//! one concrete candidate type: each path that moves brings its candidates into the common shape
//! and keeps no private candidate type behind the parameter.

/// kotlinc's `CandidateApplicability`, restricted to the failing levels krusty produces today and
/// kept in kotlinc's order, worst first. A level kotlinc ranks between two of these (visibility,
/// unsafe call, convention) is added at its kotlinc position when a path starts producing it,
/// never at a guessed one. What the diagnostic renders travels apart from the level, in the
/// [`Inapplicable::detail`] of the rejected candidate.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum ApplicabilityLevel {
    /// `INAPPLICABLE_ARGUMENTS_MAPPING_ERROR`: the arguments do not map onto the parameters.
    ArgumentsMappingError,
    /// `INAPPLICABLE`: the arguments map but have the wrong types.
    Inapplicable,
}

/// A rejected candidate's level and the data its diagnostic is built from.
pub(super) struct Inapplicable<Detail> {
    pub(super) level: ApplicabilityLevel,
    pub(super) detail: Detail,
}

/// A candidate paired with its standing for the call being selected: accepted with a rank, or
/// rejected with a level and detail.
pub(super) struct RankedCandidate<Candidate, Rank, Detail> {
    pub(super) candidate: Candidate,
    pub(super) applicability: Result<Rank, Inapplicable<Detail>>,
}

/// The rejected candidates that ranked best across the tower.
pub(super) struct InapplicableGroup<Candidate, Detail> {
    pub(super) level: ApplicabilityLevel,
    pub(super) candidates: Vec<(Candidate, Detail)>,
}

/// The tower walk. Feed it each level's ranked candidates in order with [`Tower::level`].
pub(super) struct Tower<Candidate, Detail> {
    best: Option<InapplicableGroup<Candidate, Detail>>,
}

impl<Candidate, Detail> Tower<Candidate, Detail> {
    pub(super) fn new() -> Self {
        Self { best: None }
    }

    /// Take one level. A level with a successful candidate ends the walk and returns those
    /// candidates with their ranks. Otherwise its rejected candidates compete with the best group
    /// so far, and an equal level never displaces an earlier one.
    pub(super) fn level<Rank>(
        &mut self,
        level: impl IntoIterator<Item = RankedCandidate<Candidate, Rank, Detail>>,
    ) -> Option<Vec<(Rank, Candidate)>> {
        let mut applicable = Vec::new();
        let mut rejected = Vec::new();
        for ranked in level {
            match ranked.applicability {
                Ok(rank) => applicable.push((rank, ranked.candidate)),
                Err(reason) => rejected.push((ranked.candidate, reason)),
            }
        }
        if !applicable.is_empty() {
            return Some(applicable);
        }
        let level = rejected.iter().map(|(_, reason)| reason.level).max()?;
        if self.best.as_ref().is_none_or(|best| level > best.level) {
            self.best = Some(InapplicableGroup {
                level,
                candidates: rejected
                    .into_iter()
                    .filter(|(_, reason)| reason.level == level)
                    .map(|(candidate, reason)| (candidate, reason.detail))
                    .collect(),
            });
        }
        None
    }

    /// The best rejected group of a walk that selected nothing.
    pub(super) fn into_best_inapplicable(self) -> Option<InapplicableGroup<Candidate, Detail>> {
        self.best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(
        candidate: &'static str,
        level: ApplicabilityLevel,
    ) -> RankedCandidate<&'static str, u8, ()> {
        RankedCandidate {
            candidate,
            applicability: Err(Inapplicable { level, detail: () }),
        }
    }

    fn accepted(candidate: &'static str, rank: u8) -> RankedCandidate<&'static str, u8, ()> {
        RankedCandidate {
            candidate,
            applicability: Ok(rank),
        }
    }

    #[test]
    fn an_applicable_outer_level_wins_over_an_inapplicable_inner_one() {
        let mut tower = Tower::new();
        assert!(tower
            .level([rejected("inner", ApplicabilityLevel::Inapplicable)])
            .is_none());
        assert_eq!(
            tower.level([accepted("outer", 1)]),
            Some(vec![(1, "outer")])
        );
    }

    #[test]
    fn a_level_keeps_only_its_applicable_candidates() {
        let mut tower = Tower::new();
        let level = [
            rejected("a", ApplicabilityLevel::Inapplicable),
            accepted("b", 3),
            rejected("c", ApplicabilityLevel::ArgumentsMappingError),
        ];
        assert_eq!(tower.level(level), Some(vec![(3, "b")]));
    }

    #[test]
    fn the_best_reason_wins_and_the_earliest_level_wins_among_equals() {
        let mut tower = Tower::new();
        assert!(tower
            .level([rejected("first", ApplicabilityLevel::ArgumentsMappingError)])
            .is_none());
        assert!(tower
            .level([
                rejected("second", ApplicabilityLevel::Inapplicable),
                rejected("second-mapping", ApplicabilityLevel::ArgumentsMappingError),
            ])
            .is_none());
        assert!(tower
            .level([rejected("third", ApplicabilityLevel::Inapplicable)])
            .is_none());
        let best = tower.into_best_inapplicable().expect("a rejected group");
        assert_eq!(best.level, ApplicabilityLevel::Inapplicable);
        assert_eq!(best.candidates, [("second", ())]);
    }

    #[test]
    fn an_empty_tower_has_no_group() {
        let mut tower = Tower::<&str, ()>::new();
        assert!(tower.level::<u8>(std::iter::empty()).is_none());
        assert!(tower.into_best_inapplicable().is_none());
    }
}
