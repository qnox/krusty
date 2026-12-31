//! The lexical owner of each classifier the parser hoists out of a classifier body.
//!
//! A nested classifier is published in [`File::decls`] beside its owner rather than inside it, and
//! its qualified name is only a spelling. The owner edge is recorded here, by identity, when the
//! owner itself is published: everything hoisted while its body was parsed and not yet claimed by a
//! nearer owner is its direct member.

use super::{Decl, DeclId, File, StmtId};
use crate::fx_hash::{HashMap, HashSet};

impl File {
    /// Record `owner` as the owner of the classifiers hoisted from its body, which occupy
    /// `self.decls[from..]`. Classifiers nested in a local class or an enum entry body, and
    /// anonymous-object classes, belong to those scopes instead and are never claimed.
    pub(crate) fn adopt_hoisted_classifiers(&mut self, owner: DeclId, from: usize) {
        let members = self.decls[from..]
            .iter()
            .copied()
            .filter(|&declaration| {
                declaration != owner
                    && matches!(self.decl(declaration), Decl::Class(_))
                    && !self.hoisted_classifier_owners.contains_key(&declaration)
                    && !self
                        .enum_entry_nested_classifier_owners
                        .contains_key(&declaration)
                    && !self.is_anonymous_object_class(declaration)
                    && !self
                        .local_class_nested
                        .values()
                        .any(|nested| nested.contains(&declaration))
            })
            .collect::<Vec<_>>();
        for member in members {
            self.hoisted_classifier_owners.insert(member, owner);
        }
    }

    /// The member classifiers of local classes, under the innermost local class statement that
    /// declares each, in source order: a local class written in a member's body records its own
    /// classifiers, which the enclosing local class records too. Anonymous objects are reached
    /// through their expressions instead.
    pub(crate) fn local_member_classifiers(&self) -> HashMap<StmtId, Vec<DeclId>> {
        let mut statements = self.local_class_nested.iter().collect::<Vec<_>>();
        statements.sort_unstable_by_key(|(statement, members)| (members.len(), statement.0));
        let mut claimed = HashSet::default();
        let mut direct: HashMap<StmtId, Vec<DeclId>> = HashMap::default();
        // The innermost statement records the fewest classifiers, so it claims its own first.
        for (&statement, members) in statements {
            for &member in members {
                if !self.is_anonymous_object_class(member) && claimed.insert(member) {
                    direct.entry(statement).or_default().push(member);
                }
            }
        }
        direct
    }

    /// Each `companion object` of this file, with the class that declares it.
    pub(crate) fn companion_object_owners(&self) -> HashMap<DeclId, DeclId> {
        (0u32..)
            .map(DeclId)
            .zip(&self.decl_arena)
            .filter_map(|(owner, declaration)| match declaration {
                Decl::Class(class) => class.companion.map(|companion| (companion, owner)),
                Decl::Fun(_) | Decl::Property(_) => None,
            })
            .collect()
    }

    /// Whether a classifier body or an enum entry body declares `classifier`.
    pub(crate) fn is_member_classifier(&self, classifier: DeclId) -> bool {
        self.hoisted_classifier_owners.contains_key(&classifier)
            || self
                .enum_entry_nested_classifier_owners
                .contains_key(&classifier)
            || self
                .local_class_nested
                .values()
                .any(|nested| nested.contains(&classifier))
    }

    /// Whether `classifier` is the companion object of some classifier.
    pub(crate) fn is_companion_object(&self, classifier: DeclId) -> bool {
        self.decls.iter().any(|&declaration| {
            matches!(self.decl(declaration), Decl::Class(owner) if owner.companion == Some(classifier))
        })
    }

    /// Whether kotlinc treats `classifier` as local: a function body declares it, or an object
    /// literal or an enum entry body does.
    pub(crate) fn is_local_classifier(&self, classifier: DeclId) -> bool {
        self.is_local_declaration(classifier)
            || self
                .enum_entry_nested_classifier_owners
                .contains_key(&classifier)
            || self
                .hoisted_classifier_owner(classifier)
                .is_some_and(|owner| self.is_anonymous_object_class(owner))
    }

    /// The classifier whose body declares `classifier`, or `None` for a top-level or local one.
    pub fn hoisted_classifier_owner(&self, classifier: DeclId) -> Option<DeclId> {
        self.hoisted_classifier_owners.get(&classifier).copied()
    }
}

#[cfg(test)]
mod tests;
