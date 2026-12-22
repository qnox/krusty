//! The kind and owner of a declaration, each answered by one operation.
//!
//! A declaration's stable anchor and its resolved header both record a kind and an owner, and a
//! local classifier also has a lexical root. Callers ask for the fact, never for the record that
//! happens to hold it, so no caller picks a source order of its own.

use super::{DeclarationId, DeclarationKind, ResolvedModuleIndex};

impl ResolvedModuleIndex {
    /// What `declaration` declares: its anchor's kind, which source declarations always have, or
    /// its header's kind for a declaration published without an anchor.
    pub(crate) fn declaration_kind(&self, declaration: DeclarationId) -> Option<DeclarationKind> {
        self.declaration_anchor(declaration)
            .map(|anchor| anchor.kind)
            .or_else(|| {
                self.declaration_header(declaration)
                    .map(|header| header.kind)
            })
    }

    /// The declaration that owns `declaration`: the owner its header resolved, else the one its
    /// anchor was cut under, and for a local classifier hoisted out of its body, the lexical
    /// root that body published.
    pub(crate) fn declaration_owner(&self, declaration: DeclarationId) -> Option<DeclarationId> {
        self.declaration_header(declaration)
            .and_then(|header| header.owner)
            .or_else(|| {
                self.declaration_anchor(declaration)
                    .and_then(|anchor| anchor.owner)
            })
            .or_else(|| self.local_classifier_lexical_root(declaration))
    }
}
