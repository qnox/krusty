//! Interface-delegation forwarders a class inherits as the implementation of a member of an
//! interface it adds, frozen in Pass 1.
//!
//! In `open class A(i: I) : I by i; class B(i: I) : A(i), J` the forwarder `A` generates for `I.f`
//! also implements `J.f`. `A` knows nothing of `J`, so the relation belongs to `B`.

use crate::types::TypeName;

use super::{
    DeclarationId, DelegatedPropertyLookup, ResolvedDelegatedFunctionDeclaration,
    ResolvedDelegatedMemberId, ResolvedDelegatedPropertyDeclaration,
    ResolvedFunctionOverrideTarget, ResolvedModuleIndex, ResolvedPropertyOverrideTarget,
};

/// One inherited forwarder and the interface members it implements in the inheriting class.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedInheritedForwarder {
    pub forwarder: ResolvedDelegatedMemberId,
    /// The superclass that generates the forwarder.
    pub owner: TypeName,
    /// The implemented declarations, applied as the inheriting class sees them.
    pub overridden: ResolvedInheritedForwarderDeclarations,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedInheritedForwarderDeclarations {
    Function(Vec<ResolvedDelegatedFunctionDeclaration>),
    Property(Vec<ResolvedDelegatedPropertyDeclaration>),
}

impl ResolvedInheritedForwarder {
    pub(super) fn storage_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match &self.overridden {
                ResolvedInheritedForwarderDeclarations::Function(overridden) => {
                    std::mem::size_of_val(overridden.as_slice())
                }
                ResolvedInheritedForwarderDeclarations::Property(overridden) => {
                    std::mem::size_of_val(overridden.as_slice())
                }
            }
    }

    fn functions(&self) -> &[ResolvedDelegatedFunctionDeclaration] {
        match &self.overridden {
            ResolvedInheritedForwarderDeclarations::Function(overridden) => overridden,
            ResolvedInheritedForwarderDeclarations::Property(_) => &[],
        }
    }

    fn properties(&self) -> &[ResolvedDelegatedPropertyDeclaration] {
        match &self.overridden {
            ResolvedInheritedForwarderDeclarations::Property(overridden) => overridden,
            ResolvedInheritedForwarderDeclarations::Function(_) => &[],
        }
    }

    /// The functions the forwarder implements in the inheriting class.
    pub fn function_targets(&self) -> impl Iterator<Item = ResolvedFunctionOverrideTarget> + '_ {
        self.functions().iter().map(|edge| edge.target)
    }

    /// The properties the forwarder implements in the inheriting class.
    pub fn property_targets(&self) -> impl Iterator<Item = ResolvedPropertyOverrideTarget> + '_ {
        self.properties().iter().map(|edge| edge.target)
    }

    pub(super) fn implements_function(&self, target: ResolvedFunctionOverrideTarget) -> bool {
        self.function_targets()
            .any(|implemented| implemented == target)
    }

    pub(super) fn implements_property(&self, target: DelegatedPropertyLookup) -> bool {
        self.properties()
            .iter()
            .any(|edge| target.names(edge.target, edge.external_property))
    }
}

impl ResolvedModuleIndex {
    /// The forwarders `classifier` inherits as implementations of members of the interfaces it
    /// adds to its superclass's.
    pub fn inherited_forwarders(&self, classifier: DeclarationId) -> &[ResolvedInheritedForwarder] {
        self.inherited
            .forwarders
            .get(&classifier)
            .map_or(&[], Box::as_ref)
    }

    /// Publish `classifier`'s inherited forwarders. A body-local classifier's plan is computed by
    /// every body that checks it; the first publication stands.
    pub(crate) fn publish_inherited_forwarders(
        &mut self,
        classifier: DeclarationId,
        forwarders: Vec<ResolvedInheritedForwarder>,
    ) {
        assert!(
            self.classifier_header(classifier).is_some(),
            "inherited forwarders require a published classifier"
        );
        if forwarders.is_empty() || !self.inherited_forwarders(classifier).is_empty() {
            return;
        }
        self.inherited
            .forwarders
            .insert(classifier, forwarders.into_boxed_slice());
    }
}
