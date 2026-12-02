//! The members a source class inherits from a dependency superclass as the implementation of an
//! interface member it does not itself override, frozen in Pass 1.
//!
//! A target that lays out the superclass itself (`kotlin.Enum` on Native and Wasm) has no inherited
//! slot to publish such an implementation through, so common lowering forwards to it as it does an
//! interface delegation. JVM inherits the member natively and never reads this fact.

use crate::types::TypeName;

use super::{ResolvedDelegatedFunction, ResolvedModuleIndex};
use crate::fir::DeclarationId;

/// One inherited superclass member and the superclass that declares it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedInheritedSuperclassMember {
    /// The dependency class declaring the implementation.
    pub superclass: TypeName,
    /// The forwarding declaration: the implementation is called on the receiver itself, and the
    /// overridden interface declarations are those the forwarder stands for.
    pub forwarder: ResolvedDelegatedFunction,
}

impl ResolvedModuleIndex {
    /// The superclass members `classifier` inherits as implementations of interface members, in
    /// declaration order of their names.
    pub fn inherited_superclass_members(
        &self,
        classifier: DeclarationId,
    ) -> &[ResolvedInheritedSuperclassMember] {
        self.inherited
            .superclass_members
            .get(&classifier)
            .map_or(&[], Box::as_ref)
    }

    pub(crate) fn publish_inherited_superclass_members(
        &mut self,
        classifier: DeclarationId,
        members: Vec<ResolvedInheritedSuperclassMember>,
    ) {
        assert!(
            self.classifier_header(classifier).is_some(),
            "inherited superclass members require a published classifier"
        );
        if members.is_empty() {
            return;
        }
        assert!(
            self.inherited
                .superclass_members
                .insert(classifier, members.into_boxed_slice())
                .is_none(),
            "a source classifier may publish inherited superclass members only once"
        );
    }
}
