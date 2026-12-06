//! The selected KLIB accessors for the nullable list stored by the target's Throwable layout.

use super::DependencyCallableSignature;
use crate::libraries::{ExternalCallableKind, KlibDeclarationSignature};
use crate::types::{type_name, SemanticCallableOwner, Ty};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SuppressionAccessor {
    Getter,
    Setter,
}

pub fn suppression_list_type() -> Ty {
    Ty::nullable(Ty::obj_args_name(
        type_name("kotlin/collections/MutableList"),
        &[Ty::obj("kotlin/Throwable")],
    ))
}

/// The selected member must be a serialized accessor of the exact property and have its declared
/// receiver, parameters and result. Dependency planning also authenticates its raw KLIB header.
impl SuppressionAccessor {
    pub fn from_declaration(signature: DependencyCallableSignature<'_>) -> Option<Self> {
        let Some(KlibDeclarationSignature::Accessor(accessor)) = signature.declaration else {
            return None;
        };
        let property = accessor.property();
        if signature.owner != SemanticCallableOwner::Classifier(type_name("kotlin/Throwable"))
            || signature.kind != ExternalCallableKind::Member
            || property.package().segments() != ["kotlin"]
            || property.declaration().segments() != ["Throwable", "suppressedExceptionsList"]
            || accessor.name() != signature.name
        {
            return None;
        }
        let list = suppression_list_type();
        match (signature.name, signature.parameters, signature.result) {
            ("<get-suppressedExceptionsList>", [], result) if result == list => Some(Self::Getter),
            ("<set-suppressedExceptionsList>", [value], Ty::Unit) if *value == list => {
                Some(Self::Setter)
            }
            _ => None,
        }
    }
}
