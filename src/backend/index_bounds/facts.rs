//! What is known about the integers of one program point: for every pair of terms, the least
//! bound of their difference.

/// One integer a constraint speaks of, numbered by the walk that tracks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Term(pub(super) usize);

impl Term {
    /// The number zero, which turns a constraint into a bound of one term.
    pub(super) const ZERO: Self = Self(0);
    /// A value being assigned, while the facts of the slot it replaces are still about the old one.
    pub(super) const ASSIGNED: Self = Self(1);
    /// The first term the walk numbers itself.
    pub(super) const FIRST: usize = 2;
}

/// Bounds are kept in one machine word, so that closing the matrix stays cheap. A bound past what
/// it holds is weakened: one too large to say anything is dropped, one too small is raised.
const UNBOUNDED: i64 = i64::MAX;

fn stored(bound: i128) -> i64 {
    i64::try_from(bound).unwrap_or(if bound < 0 { i64::MIN } else { UNBOUNDED })
}

/// The bound that two bounds in a chain give together. A chain with an unbounded link stays
/// unbounded, also where the other link would bring the sentinel back into range.
fn chained(first: i64, second: i64) -> i64 {
    if first == UNBOUNDED || second == UNBOUNDED {
        return UNBOUNDED;
    }
    match first.checked_add(second) {
        Some(sum) => sum,
        None if first < 0 => i64::MIN,
        None => UNBOUNDED,
    }
}

/// The constraints of a reachable program point, closed under what follows from them: entry
/// `(left, right)` is the least bound of `left - right`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Facts {
    terms: usize,
    bounds: Vec<i64>,
}

impl Facts {
    /// Nothing known about `terms` terms.
    pub(super) fn new(terms: usize) -> Self {
        let mut bounds = vec![UNBOUNDED; terms * terms];
        for term in 0..terms {
            bounds[term * terms + term] = 0;
        }
        Self { terms, bounds }
    }

    fn at(&self, left: usize, right: usize) -> i64 {
        self.bounds[left * self.terms + right]
    }

    /// The least bound of `left - right`, when there is one.
    pub(super) fn bound(&self, left: Term, right: Term) -> Option<i128> {
        let bound = self.at(left.0, right.0);
        (bound != UNBOUNDED).then_some(bound.into())
    }

    pub(super) fn implies(&self, left: Term, right: Term, bound: i128) -> bool {
        i128::from(self.at(left.0, right.0)) <= bound && self.at(left.0, right.0) != UNBOUNDED
    }

    /// Record `left - right <= bound`. Answers `false` where that contradicts what is known, so
    /// that the point is never reached.
    #[must_use]
    pub(super) fn assume(&mut self, left: Term, right: Term, bound: i128) -> bool {
        if self
            .bound(right, left)
            .is_some_and(|back| back.saturating_add(bound) < 0)
        {
            return false;
        }
        let bound = stored(bound);
        if bound >= self.at(left.0, right.0) {
            return true;
        }
        let terms = self.terms;
        // What the new constraint joins: everything bounding `left` with everything `right` bounds.
        // The rows are updated in place: the constraint is consistent with what is known, so it
        // tightens nothing in `right`'s own row.
        for from in 0..terms {
            let into = self.at(from, left.0);
            if into == UNBOUNDED {
                continue;
            }
            let through = chained(into, bound);
            for to in 0..terms {
                let onward = self.at(right.0, to);
                if onward != UNBOUNDED {
                    let entry = &mut self.bounds[from * terms + to];
                    *entry = (*entry).min(chained(through, onward));
                }
            }
        }
        true
    }

    /// Forget `term`, keeping what followed through it about the others.
    pub(super) fn forget(&mut self, term: Term) {
        for other in 0..self.terms {
            if other != term.0 {
                self.bounds[term.0 * self.terms + other] = UNBOUNDED;
                self.bounds[other * self.terms + term.0] = UNBOUNDED;
            }
        }
    }

    /// Give [`Term::ASSIGNED`]'s constraints to `name`, which holds none, and forget the former.
    pub(super) fn name_assigned(&mut self, name: Term) {
        let assigned = Term::ASSIGNED.0;
        for other in 0..self.terms {
            if other != assigned && other != name.0 {
                self.bounds[name.0 * self.terms + other] = self.at(assigned, other);
                self.bounds[other * self.terms + name.0] = self.at(other, assigned);
            }
        }
        self.forget(Term::ASSIGNED);
    }

    /// What holds where either of two program points may have been reached from.
    pub(super) fn either(first: Option<Self>, second: Option<Self>) -> Option<Self> {
        let (mut first, second) = match (first, second) {
            (Some(first), Some(second)) => (first, second),
            (first, second) => return first.or(second),
        };
        for (bound, &other) in first.bounds.iter_mut().zip(&second.bounds) {
            *bound = (*bound).max(other);
        }
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const I: Term = Term(2);
    const N: Term = Term(3);

    #[test]
    fn a_bound_follows_through_another_term_and_survives_forgetting_it() {
        let mut facts = Facts::new(4);
        assert!(facts.assume(I, N, -1));
        assert!(facts.assume(N, Term::ZERO, 10));
        assert_eq!(facts.bound(I, Term::ZERO), Some(9));
        facts.forget(N);
        assert_eq!(facts.bound(I, Term::ZERO), Some(9));
        assert_eq!(facts.bound(I, N), None);
    }

    #[test]
    fn a_join_keeps_the_weaker_bound_and_drops_one_only_one_side_has() {
        let mut first = Facts::new(4);
        assert!(first.assume(I, N, -1));
        assert!(first.assume(Term::ZERO, I, 0));
        let mut second = Facts::new(4);
        assert!(second.assume(I, N, 0));
        let joined = Facts::either(Some(first), Some(second)).expect("reachable");
        assert_eq!(joined.bound(I, N), Some(0));
        assert_eq!(joined.bound(Term::ZERO, I), None);
    }

    #[test]
    fn a_contradiction_is_reported() {
        let mut facts = Facts::new(4);
        assert!(facts.assume(I, N, -1));
        assert!(!facts.assume(N, I, 0));
    }

    #[test]
    fn a_chain_that_leaves_the_stored_range_stays_unbounded() {
        const X: Term = Term(2);
        const Y: Term = Term(3);
        const Z: Term = Term(4);
        let most = i128::from(i64::MAX);
        let mut facts = Facts::new(5);
        assert!(facts.assume(X, Y, most - 5));
        assert!(facts.assume(Z, Term::ZERO, -100));
        assert!(facts.assume(Y, Z, 10));
        // `x = MAX - 95`, `y = -90`, `z = -100` satisfies all three.
        assert!(!facts.implies(X, Term::ZERO, most - 96));
    }
}
