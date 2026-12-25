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
        match self.try_get_or_derive(identity, || Ok::<_, std::convert::Infallible>(derive())) {
            Ok(fact) => fact,
            Err(never) => match never {},
        }
    }

    pub(super) fn try_get_or_derive<E>(
        &self,
        identity: &KlibDependencyCallable,
        derive: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        if let Some(fact) = self
            .facts
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(identity)
        {
            return Ok(Arc::clone(fact));
        }
        let derived = Arc::new(derive()?);
        Ok(Arc::clone(
            self.facts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(identity.clone())
                .or_insert(derived),
        ))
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
