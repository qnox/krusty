//! What a declaration's receiver is, decided once for every phase that reads it.
//!
//! A `companion` declaration (a `companion { … }` block member or a `companion fun C.f()`) is
//! looked up as an extension on its classifier, but its receiver only names the classifier it is
//! associated with. That association is a name-resolution coordinate, never a value parameter, and
//! it is the bare classifier: it carries no type arguments, not even the implicit outer ones an
//! inner classifier's spelling resolves with.

use crate::types::TypeName;

use super::{
    DeclarationFlags, DeclarationId, ResolvedCallableHeader, ResolvedModuleIndex,
    ResolvedPropertyHeader, ResolvedTy,
};

/// A declaration's receiver: a value the declaration takes, or the classifier a `companion`
/// declaration is associated with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredReceiver {
    Value(ResolvedTy),
    AssociatedClassifier(TypeName),
}

impl DeclaredReceiver {
    /// The receiver value the declaration takes, `None` for a companion association.
    pub fn value(self) -> Option<ResolvedTy> {
        match self {
            Self::Value(receiver) => Some(receiver),
            Self::AssociatedClassifier(_) => None,
        }
    }

    pub fn associated_classifier(self) -> Option<TypeName> {
        match self {
            Self::Value(_) => None,
            Self::AssociatedClassifier(classifier) => Some(classifier),
        }
    }
}

impl ResolvedModuleIndex {
    /// The receiver `callable` declares, if it declares one.
    pub fn callable_receiver(&self, callable: ResolvedCallableHeader) -> Option<DeclaredReceiver> {
        self.declared_receiver(callable.declaration, callable.shape.extension_receiver)
    }

    /// The receiver `property` declares, if it declares one.
    pub fn property_receiver(&self, property: ResolvedPropertyHeader) -> Option<DeclaredReceiver> {
        self.declared_receiver(property.declaration, property.extension_receiver)
    }

    pub(super) fn declared_receiver(
        &self,
        declaration: DeclarationId,
        receiver: Option<ResolvedTy>,
    ) -> Option<DeclaredReceiver> {
        let receiver = receiver?;
        let companion = self
            .declaration_header(declaration)
            .is_some_and(|header| header.flags.has(DeclarationFlags::COMPANION));
        if companion {
            receiver
                .get()
                .non_null()
                .obj_internal()
                .map(DeclaredReceiver::AssociatedClassifier)
        } else {
            Some(DeclaredReceiver::Value(receiver))
        }
    }
}
