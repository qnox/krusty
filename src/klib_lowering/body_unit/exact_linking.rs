//! The one exact producer declaration a serialized body call is linked to, for the positive facts
//! (intrinsics, reflection, suspension) that name a single declaration.

use super::*;
use crate::libraries::KlibDependencyCallable;

impl Linker<'_, '_> {
    /// The declaration `signature` is linked to exactly. A missing or ambiguous link is no
    /// positive fact: the call's own linking reports the canonical producer-origin ambiguity.
    pub(super) fn exactly_linked(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Option<KlibDependencyCallable> {
        match self
            .sources
            .bodies
            .linked_origin(&self.active_module, signature)
        {
            KlibCalleeOrigin::Exact(identity) => Some(identity),
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Ambiguous => None,
        }
    }
}
