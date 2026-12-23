//! The kind and owner of a declaration, each answered by one operation.
//!
//! A declaration's stable anchor and its resolved header both record a kind and an owner, and a
//! local classifier also has a lexical root. Callers ask for the fact, never for the record that
//! happens to hold it, so no caller picks a source order of its own.
//!
//! The records are not disjoint: every source declaration has an anchor from the inventory, and
//! the header is published for it after signature finalization, so a published declaration is
//! covered by both. They describe one declaration, so where both record a fact they agree, and a
//! disagreement is a broken invariant that stops here instead of being resolved by a source order.
//! A declaration published without an anchor has only its header, and one not yet finalized has
//! only its anchor.

use super::{DeclarationId, DeclarationKind, ResolvedModuleIndex};

impl ResolvedModuleIndex {
    /// What `declaration` declares: the kind its anchor and its header both record, or the one
    /// that exists.
    pub(crate) fn declaration_kind(&self, declaration: DeclarationId) -> Option<DeclarationKind> {
        let anchor = self
            .declaration_anchor(declaration)
            .map(|anchor| anchor.kind);
        let header = self
            .declaration_header(declaration)
            .map(|header| header.kind);
        if let (Some(anchor), Some(header)) = (anchor, header) {
            assert!(
                anchor == header,
                "declaration {declaration:?} is a {anchor:?} by its anchor and a {header:?} by its header"
            );
        }
        anchor.or(header)
    }

    /// The declaration that owns `declaration`: the owner its header resolved, else the one its
    /// anchor was cut under, and for a local classifier hoisted out of its body, the lexical
    /// root that body published. A hoisted local classifier is the one declaration whose anchor
    /// is cut under the place it was hoisted to, so its resolved owner may differ from it; any
    /// other declaration that both records give an owner has the same owner in both.
    pub(crate) fn declaration_owner(&self, declaration: DeclarationId) -> Option<DeclarationId> {
        let resolved = self
            .declaration_header(declaration)
            .and_then(|header| header.owner);
        let anchored = self
            .declaration_anchor(declaration)
            .and_then(|anchor| anchor.owner);
        let lexical_root = self.local_classifier_lexical_root(declaration);
        if let (Some(resolved), Some(anchored), None) = (resolved, anchored, lexical_root) {
            assert!(
                resolved == anchored,
                "declaration {declaration:?} is owned by {anchored:?} by its anchor and {resolved:?} by its header"
            );
        }
        resolved.or(anchored).or(lexical_root)
    }
}
