//! Checked override facts for the dependency classes a source unit names.
//!
//! An expanded library body calls a supertype's member on a value it knows only by its bound
//! (`Comparable.compareTo` on a `R : Comparable<R>`). Where the value is an instance of exactly one
//! class, the member that runs is the one that class overrides the supertype's with. The checker
//! derives it from the member hierarchy's override edges for every class nothing extends that the
//! unit names; common IR carries the answer, so no later phase reopens the hierarchy.

use super::{BuiltinImplementation, ExternalCallableId};
use crate::fx_hash::HashMap;
use crate::types::{Ty, TypeName};

/// The function a class overrides a dependency supertype's member function with.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassMemberOverride {
    /// The supertype's member.
    pub overridden: ExternalCallableId,
    /// The declaration the class runs for it, its own or the nearest one it inherits.
    pub function: ExternalCallableId,
    /// That declaration's own parameter and result types, before use-site substitution.
    pub params: Box<[Ty]>,
    pub ret: Ty,
}

/// The facts the checker derives about external members from a unit's selections, which common IR
/// carries to the handoff.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ExternalMemberFacts {
    /// What each builtin class runs for each member the unit selected.
    pub(crate) builtin_implementations: HashMap<ExternalCallableId, Box<[BuiltinImplementation]>>,
    /// The supertype members each class nothing extends overrides, for the dependency classes the
    /// unit names.
    pub(crate) class_overrides: HashMap<TypeName, Box<[ClassMemberOverride]>>,
}

impl ExternalMemberFacts {
    /// The function `class` overrides `member` with, if the unit names `class` and it does.
    pub(crate) fn class_override(
        &self,
        member: ExternalCallableId,
        class: TypeName,
    ) -> Option<&ClassMemberOverride> {
        self.class_overrides
            .get(&class)?
            .iter()
            .find(|declaration| declaration.overridden == member)
    }

    /// Add the facts of another unit of the same compilation; a member with two different facts is
    /// the error.
    pub(crate) fn merge(&mut self, other: &Self) -> Result<(), ExternalCallableId> {
        self.merge_builtin_implementations(&other.builtin_implementations)?;
        for (&class, overrides) in &other.class_overrides {
            match self.class_overrides.get(&class) {
                Some(existing) if existing == overrides => {}
                Some(existing) => {
                    let differing = existing
                        .iter()
                        .zip(overrides)
                        .find(|(left, right)| left != right)
                        .map(|(left, _)| left)
                        .or_else(|| existing.iter().chain(overrides).last());
                    return Err(differing
                        .expect("two different override lists hold a declaration")
                        .overridden);
                }
                None => {
                    self.class_overrides.insert(class, overrides.clone());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn merge_builtin_implementations(
        &mut self,
        other: &HashMap<ExternalCallableId, Box<[BuiltinImplementation]>>,
    ) -> Result<(), ExternalCallableId> {
        for (&identity, facts) in other {
            match self.builtin_implementations.get(&identity) {
                Some(existing) if existing == facts => {}
                Some(_) => return Err(identity),
                None => {
                    self.builtin_implementations.insert(identity, facts.clone());
                }
            }
        }
        Ok(())
    }
}
