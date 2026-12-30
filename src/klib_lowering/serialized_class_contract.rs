//! The class contract of a class only a library's serialized IR declares.
//!
//! A compiler plugin can add a class to a library's IR that the library's metadata never
//! publishes, as the Compose compiler does for a file's `ComposableSingletons` object. No provider
//! records such a class, so its contract is read from the one serialized declaration instead.
//! Only a non-generic object or enum is read: its formals are the empty list a provider would
//! record, and its one constructor is its primary. No other class kind serializes which of its
//! constructors is the primary, so no other kind has a contract here.

use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{KlibBodyClassContract, KlibBodyClassParameters, TypeKind};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::KlibIrSymbolKind;
use crate::metadata::semantic::{
    class_is_inner, class_is_value, class_kind, declaration_modality, declaration_visibility,
};
use crate::types::TypeName;

/// The contract of the non-generic class `signature` that `module` serializes as `classifier`,
/// or `None` when no one such class is serialized, it has type parameters, or it is not an object
/// or an enum.
pub(crate) fn serialized_class_contract(
    bodies: &KlibDeclarationBodies,
    module: &str,
    signature: &KlibPublicIdSignature,
    classifier: TypeName,
) -> Option<KlibBodyClassContract> {
    let (arena, class) = bodies.class_header(module, signature).ok().flatten()?;
    if class.base.symbol.kind != KlibIrSymbolKind::Class || !class.type_parameters.is_empty() {
        return None;
    }
    let kind = class_kind(class.base.flags);
    // A class that declares its own instances has one constructor, its primary.
    if kind != TypeKind::Object && kind != TypeKind::Enum {
        return None;
    }
    let mut constructors = class
        .members
        .iter()
        .filter_map(|member| match member {
            KlibIrMember::Function(function) => Some(arena.function(*function)),
            _ => None,
        })
        .filter(|function| function.constructor);
    let primary = match (constructors.next(), constructors.next()) {
        (Some(constructor), None) => match &constructor.base.symbol.signature {
            crate::metadata::klib_ir::KlibIrSignature::Public(primary) => Some((
                primary.clone(),
                declaration_visibility(constructor.base.flags),
            )),
            _ => None,
        },
        _ => None,
    };
    let (primary_constructor, primary_constructor_visibility) = match primary {
        Some((signature, visibility)) => (Some(signature), Some(visibility)),
        None => (None, None),
    };
    Some(KlibBodyClassContract {
        module: module.to_owned(),
        signature: signature.clone(),
        classifier,
        parameters: KlibBodyClassParameters {
            formals: Box::default(),
            bounds: Box::default(),
            variances: Box::default(),
            own_count: 0,
        },
        kind,
        modality: declaration_modality(class.base.flags),
        is_value: class_is_value(class.base.flags),
        is_inner: class_is_inner(class.base.flags),
        is_expect: false,
        is_external: crate::metadata::semantic::class_is_external(class.base.flags),
        primary_constructor,
        primary_constructor_visibility,
        hidden: declaration_visibility(class.base.flags) == crate::types::Visibility::Private,
        compiled_constructors: Default::default(),
        struct_type: None,
        struct_layout: None,
    })
}
