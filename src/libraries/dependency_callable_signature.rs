//! The declared semantic signature of a dependency function a target may realize itself.

use super::{ExternalCallableKind, KlibDeclarationSignature};
use crate::types::{type_name, SemanticCallableOwner, Ty, TyKind};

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

impl DependencyCallableSignature<'_> {
    /// Kotlin/Native's reified `kotlinx.cinterop.convert` extensions are realized at the call,
    /// with the integer receiver stated by the declaration and the result bound by the caller.
    pub fn native_c_integer_conversion(self) -> Option<Ty> {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return None;
        };
        let [receiver] = self.parameters else {
            return None;
        };
        (self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "convert"
            && self.kind == ExternalCallableKind::Extension
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["convert"]
            && !self.result.is_nullable()
            && matches!(self.result.kind(), TyKind::TyParam(_, _))
            && matches!(
                *receiver,
                Ty::Byte
                    | Ty::Short
                    | Ty::Int
                    | Ty::Long
                    | Ty::UByte
                    | Ty::UShort
                    | Ty::UInt
                    | Ty::ULong
            ))
        .then_some(*receiver)
    }
}
