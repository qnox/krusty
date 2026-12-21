//! Whether one candidate of a call's selection accepts the call, and when it does not, why.
//!
//! kotlinc's tower collects the candidates of each level together with their applicability. A
//! level with only inapplicable candidates does not end the walk, and when no level has an
//! applicable one the failure that ranks best across the whole tower is reported. Every selection
//! path expresses a candidate's standing in this one shape so that the ranking can be shared.

/// Why a candidate does not accept the call, ordered from worst to best as kotlinc ranks a failed
/// candidate group.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum InapplicableReason {
    /// The arguments do not map onto the candidate's parameters.
    ArgumentMapping,
    /// The arguments map, but their types are rejected.
    TypeMismatch,
}

/// A candidate paired with its standing for the call being selected: accepted with a rank, or
/// rejected for a reason.
pub(super) struct RankedCandidate<Candidate, Rank> {
    pub(super) candidate: Candidate,
    pub(super) applicability: Result<Rank, InapplicableReason>,
}

impl<Candidate, Rank> RankedCandidate<Candidate, Rank> {
    pub(super) fn new(
        candidate: Candidate,
        applicability: Result<Rank, InapplicableReason>,
    ) -> Self {
        Self {
            candidate,
            applicability,
        }
    }
}

/// The applicable candidates of a level with their ranks. A level that has none contributes
/// nothing to the selection, whatever its rejected candidates' reasons.
pub(super) fn applicable_in_level<Candidate, Rank>(
    level: impl IntoIterator<Item = RankedCandidate<Candidate, Rank>>,
) -> Vec<(Rank, Candidate)> {
    level
        .into_iter()
        .filter_map(|ranked| Some((ranked.applicability.ok()?, ranked.candidate)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_applicable_candidates_of_a_level_are_kept() {
        let level = [
            RankedCandidate::new("a", Err(InapplicableReason::TypeMismatch)),
            RankedCandidate::new("b", Ok(3)),
            RankedCandidate::new("c", Err(InapplicableReason::ArgumentMapping)),
        ];
        assert_eq!(applicable_in_level(level), [(3, "b")]);
    }

    #[test]
    fn a_level_with_only_rejected_candidates_selects_nothing() {
        let level = [RankedCandidate::<_, u8>::new(
            "a",
            Err(InapplicableReason::ArgumentMapping),
        )];
        assert!(applicable_in_level(level).is_empty());
    }
}
