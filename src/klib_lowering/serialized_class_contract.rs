//! The class contract of a class only a library's serialized IR declares.
//!
//! A compiler plugin can add a class to a library's IR that the library's metadata never
//! publishes, as the Compose compiler does for a file's `ComposableSingletons` object. No provider
//! records such a class, so its contract is read from the one serialized declaration instead.
//! Only a non-generic class is read: its formals are the empty list a provider would record.

use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{KlibBodyClassContract, KlibBodyClassParameters, TypeKind};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::KlibIrSymbolKind;
use crate::metadata::semantic::{
    class_is_inner, class_is_value, class_kind, declaration_modality, declaration_visibility,
};
use crate::types::TypeName;

/// Whether `module` serializes the class `signature` as one a compiler plugin added to the
/// library's IR. Library metadata never declares such a class, so no provider records it and its
/// serialized declaration is its one contract.
pub(crate) fn is_plugin_added_class(
    bodies: &KlibDeclarationBodies,
    module: &str,
    signature: &KlibPublicIdSignature,
) -> bool {
    bodies
        .class_header(module, signature)
        .ok()
        .flatten()
        .is_some_and(|(_, class)| class.base.generated_by_plugin())
}

/// The contract of the non-generic class `signature` that `module` serializes as `classifier`,
/// or `None` when no one such class is serialized or it has type parameters.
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
    // A class that declares its own instances has one constructor, its primary. No other
    // class kind serializes which of its constructors is the primary.
    let primary_constructor = (kind == TypeKind::Object || kind == TypeKind::Enum)
        .then(|| {
            let mut constructors = class
                .members
                .iter()
                .filter_map(|member| match member {
                    KlibIrMember::Function(function) => Some(arena.function(*function)),
                    _ => None,
                })
                .filter(|function| function.constructor);
            let (Some(constructor), None) = (constructors.next(), constructors.next()) else {
                return None;
            };
            match &constructor.base.symbol.signature {
                crate::metadata::klib_ir::KlibIrSignature::Public(primary) => Some((
                    primary.clone(),
                    declaration_visibility(constructor.base.flags),
                )),
                _ => None,
            }
        })
        .flatten();
    let (primary_constructor, primary_constructor_visibility) = match primary_constructor {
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
        compiled_constructors: Default::default(),
    })
}
