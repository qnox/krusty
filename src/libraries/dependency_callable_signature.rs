//! The declared semantic signature of a dependency function a target may realize itself.

use super::ExternalCallableKind;
use crate::types::{SemanticCallableOwner, Ty};

/// The declared semantic signature of a dependency function: the namespace that declares it, its
/// name, its kind, its declared parameters (an extension's receiver first) and its result. It
/// carries no physical ABI or implementation choice. A target recognizes the exact declarations
/// of its own runtime by this shape, as it recognizes a getter by `DependencyGetterSignature`;
/// the provider authenticates the declaration's serialized header before the target realizes it.
#[derive(Clone, Copy, Debug)]
pub struct DependencyCallableSignature<'a> {
    pub owner: SemanticCallableOwner,
    pub name: &'a str,
    pub kind: ExternalCallableKind,
    pub parameters: &'a [Ty],
    pub result: Ty,
    /// Serialized declaration selected by the KLIB provider, when the callable has one.
    pub declaration: Option<&'a super::KlibDeclarationSignature>,
}
