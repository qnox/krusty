//! The type statements that hold on every path into a region reached through alternatives.
//!
//! `a is A || a is B` and `is A, is B ->` prove neither `A` nor `B`, but they prove every type that
//! both alternatives imply (K2 smart-casts the value to the intersection of the common
//! supertypes). The facts of each alternative are collected once by the ordinary condition walk;
//! this module only joins them.

use super::*;

impl Checker<'_> {
    /// Join the facts of alternatives: a path keeps the minimal set of types that each alternative
    /// proves for it. A path some alternative says nothing about proves nothing.
    pub(super) fn join_alternative_narrowings(
        &self,
        alternatives: &[Vec<FlowNarrowing>],
    ) -> Vec<FlowNarrowing> {
        let Some((first, rest)) = alternatives.split_first() else {
            return Vec::new();
        };
        let context = crate::assignable::TyCtx::new();
        let mut result: Vec<FlowNarrowing> = Vec::new();
        for (path, _) in first {
            if result.iter().any(|(seen, _)| seen == path) {
                continue;
            }
            let facts = |alternative: &Vec<FlowNarrowing>| {
                alternative
                    .iter()
                    .filter_map(|(candidate, ty)| (candidate == path).then_some(*ty))
                    .collect::<Vec<_>>()
            };
            let mut joined = facts(first);
            for alternative in rest {
                let proven = facts(alternative);
                if proven.is_empty() {
                    joined.clear();
                    break;
                }
                joined = self.weakest_common_facts(&context, &joined, &proven);
                if joined.is_empty() {
                    break;
                }
            }
            result.extend(joined.into_iter().map(|ty| (path.clone(), ty)));
        }
        result
    }

    /// The minimal types implied by both intersections of facts.
    fn weakest_common_facts(
        &self,
        context: &crate::assignable::TyCtx,
        left: &[Ty],
        right: &[Ty],
    ) -> Vec<Ty> {
        let implied_by_right = |candidate: Ty| {
            right
                .iter()
                .any(|fact| crate::assignable::is_subtype(context, self, *fact, candidate))
        };
        let mut common: Vec<Ty> = Vec::new();
        let mut pending: Vec<Ty> = left.to_vec();
        let mut visited: Vec<Ty> = Vec::new();
        while let Some(candidate) = pending.pop() {
            if visited.contains(&candidate) {
                continue;
            }
            visited.push(candidate);
            if implied_by_right(candidate) {
                if candidate != Ty::obj_name(crate::types::wk::any())
                    && !common.contains(&candidate)
                {
                    common.push(candidate);
                }
                // Its own supertypes are implied too and add nothing to the minimal set.
                continue;
            }
            pending.extend(crate::assignable::TypeOracle::direct_supertypes(
                self, candidate,
            ));
        }
        // Keep only the minimal facts: drop one another kept fact already implies.
        let snapshot = common.clone();
        common.retain(|fact| {
            !snapshot.iter().any(|other| {
                other != fact && crate::assignable::is_subtype(context, self, *other, *fact)
            })
        });
        common
    }
}
