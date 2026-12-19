//! Facts derived from one serialized body, kept with the libraries they were derived from.
//!
//! Such a fact is a function of the linked libraries and the body's exact identity alone, so every
//! compilation over the same libraries, on any thread, reads the one derivation instead of
//! traversing the body's tree again.

use std::sync::{Arc, RwLock};

use crate::fx_hash::HashMap;
use crate::libraries::KlibDependencyCallable;

/// One kind of fact, by the body it describes.
pub(super) struct BodyFacts<T> {
    facts: RwLock<HashMap<KlibDependencyCallable, Arc<T>>>,
}

impl<T> Default for BodyFacts<T> {
    fn default() -> Self {
        Self {
            facts: RwLock::default(),
        }
    }
}

impl<T> BodyFacts<T> {
    /// The fact of `identity`, from `derive` on its first request. `derive` reads the libraries and
    /// may ask for another body's fact, so no lock is held across it; when two threads derive one
    /// body at once, both get the fact that was stored first.
    pub(super) fn get_or_derive(
        &self,
        identity: &KlibDependencyCallable,
        derive: impl FnOnce() -> T,
    ) -> Arc<T> {
        if let Some(fact) = self
            .facts
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(identity)
        {
            return Arc::clone(fact);
        }
        let derived = Arc::new(derive());
        Arc::clone(
            self.facts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(identity.clone())
                .or_insert(derived),
        )
    }
}

/// The answers of one question over the linked libraries, by the question asked.
///
/// The libraries are immutable once linked, so an answer is a function of its question alone and
/// every member of a class that asks it reads the one derivation.
pub(super) struct Answers<Q, A> {
    answers: RwLock<HashMap<Q, A>>,
}

impl<Q, A> Default for Answers<Q, A> {
    fn default() -> Self {
        Self {
            answers: RwLock::default(),
        }
    }
}

impl<Q: Eq + std::hash::Hash, A: Clone> Answers<Q, A> {
    /// The answer to `question`, from `derive` on its first request. No lock is held across
    /// `derive`; when two threads derive one answer at once, both get the one stored first.
    pub(super) fn get_or_derive(&self, question: Q, derive: impl FnOnce() -> A) -> A {
        if let Some(answer) = self
            .answers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&question)
        {
            return answer.clone();
        }
        let derived = derive();
        self.answers
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(question)
            .or_insert(derived)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::KlibDeclarationSignature;
    use crate::metadata::id_signature::KlibPublicIdSignature;

    fn body(name: &str) -> KlibDependencyCallable {
        KlibDependencyCallable {
            module: "lib".to_owned(),
            declaration: KlibDeclarationSignature::Public(
                KlibPublicIdSignature::classifier(crate::types::type_name("demo/Owner"))
                    .member_function(name, name),
            ),
        }
    }

    #[test]
    fn an_answer_is_derived_once_for_each_question() {
        let answers = Answers::<&str, usize>::default();
        let mut derivations = 0;
        let first = answers.get_or_derive("q", || {
            derivations += 1;
            1
        });
        let again = answers.get_or_derive("q", || {
            derivations += 1;
            2
        });
        let other = answers.get_or_derive("r", || 3);
        assert_eq!((first, again, other, derivations), (1, 1, 3, 1));
    }

    #[test]
    fn a_fact_is_derived_once_for_each_body() {
        let facts = BodyFacts::<usize>::default();
        let mut derivations = 0;
        let first = facts.get_or_derive(&body("f"), || {
            derivations += 1;
            1
        });
        let again = facts.get_or_derive(&body("f"), || {
            derivations += 1;
            2
        });
        let other = facts.get_or_derive(&body("g"), || {
            derivations += 1;
            3
        });
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!((*first, *other, derivations), (1, 3, 2));
    }

    #[test]
    fn a_derivation_may_ask_for_another_body() {
        let facts = BodyFacts::<usize>::default();
        let outer = facts.get_or_derive(&body("f"), || *facts.get_or_derive(&body("g"), || 4) + 1);
        assert_eq!(*outer, 5);
        assert_eq!(*facts.get_or_derive(&body("g"), || 0), 4);
    }
}
