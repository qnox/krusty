//! Exact selected declaration owner as the native runtime tables see it.

use super::classifier_matches;
use krusty::types::{SemanticCallableOwner, Ty, TypeName};

/// Exact selected declaration owner as the native runtime tables see it.
///
/// `physical` remains the provider-interned emission identity. `semantic` is the exact source
/// namespace frozen from the provider; a JVM facade and a KLIB package can therefore share one
/// comparison, while a mapped JVM class cannot erase the Kotlin classifier that declared a member.
#[derive(Clone, Copy)]
pub(crate) struct DeclarationOwner {
    physical: TypeName,
    semantic: Option<SemanticCallableOwner>,
}

impl DeclarationOwner {
    pub(crate) fn callable(physical: TypeName, semantic: Option<SemanticCallableOwner>) -> Self {
        Self { physical, semantic }
    }

    pub(crate) fn physical(self) -> TypeName {
        self.physical
    }

    /// Render the already-recorded semantic namespace for an unsupported-call diagnostic. This is
    /// a boundary conversion only; dispatch continues to compare interned identities above.
    pub(crate) fn diagnostic_name(self) -> String {
        match self.semantic {
            Some(SemanticCallableOwner::Package(owner)) => {
                format!("package {}", owner.render().replace('/', "."))
            }
            Some(SemanticCallableOwner::Classifier(owner)) => {
                format!("classifier {}", owner.render().replace('/', "."))
            }
            None => "unknown semantic owner".to_string(),
        }
    }

    pub(crate) fn semantic_classifier(self) -> Option<TypeName> {
        match self.semantic {
            Some(SemanticCallableOwner::Classifier(owner)) => Some(owner),
            Some(SemanticCallableOwner::Package(_)) | None => None,
        }
    }

    /// A member's owner that is the classifier `physical` itself.
    pub(crate) fn classifier(physical: TypeName) -> Self {
        Self {
            physical,
            semantic: Some(SemanticCallableOwner::Classifier(physical)),
        }
    }

    pub(crate) fn package_matches(self, package: &str) -> bool {
        matches!(
            self.semantic,
            Some(SemanticCallableOwner::Package(owner)) if owner.matches(package)
        )
    }

    pub(super) fn package_is(self, package: TypeName) -> bool {
        self.semantic == Some(SemanticCallableOwner::Package(package))
    }

    /// Whether this declares its members on one of the unsigned arrays (`UIntArray`, …).
    pub(super) fn is_unsigned_array_class(self) -> bool {
        match self.semantic {
            Some(SemanticCallableOwner::Classifier(owner)) => {
                krusty::types::prim_array_element(owner).is_some_and(Ty::is_unsigned)
            }
            Some(SemanticCallableOwner::Package(_)) => false,
            None => false,
        }
    }

    /// Whether the declaration is a member of a classifier. Kotlin admits no member of `Any`'s
    /// signatures that does not override `Any`'s, so an interface that redeclares one
    /// (`KClass.hashCode`) answers the same member even where a KLIB body records no edge.
    pub(super) fn is_classifier_member(self) -> bool {
        matches!(self.semantic, Some(SemanticCallableOwner::Classifier(_)))
    }

    pub(super) fn classifier_matches(self, kotlin: &str) -> bool {
        match self.semantic {
            Some(SemanticCallableOwner::Classifier(owner)) => classifier_matches(owner, kotlin),
            Some(SemanticCallableOwner::Package(_)) => false,
            None => classifier_matches(self.physical, kotlin),
        }
    }
}
