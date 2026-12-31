//! Kotlin/Native forward declarations.
//!
//! A C header may name a struct it never defines (`DIR` is `struct __dirstream`), and a function
//! may take or return a pointer to it. Kotlin/Native gives that struct a class of its own, in the
//! package `cnames.structs`, which extends `kotlinx.cinterop.COpaque` and declares no members. No
//! KLIB serializes the class: each library lists the ones it forward-declares in its manifest, and
//! the compiler declares them, as it declares `FunctionN`. Only a name a library's manifest lists
//! is a class.

use std::sync::Arc;

use crate::libraries::{ClassifierInheritance, LibraryType, TypeKind};
use crate::types::{type_name, type_name_child, ClassifierDeclarationName, Ty, TypeName};

/// The package of the classes standing for forward-declared C structs.
pub fn structs_package() -> TypeName {
    type_name("cnames/structs")
}

/// The class a manifest names as `cnames.structs.<tag>`, or `None` for any other forward
/// declaration (the Objective-C ones are not modelled).
pub fn struct_class_named(manifest_name: &str) -> Option<TypeName> {
    let tag = manifest_name.strip_prefix("cnames.structs.")?;
    (!tag.is_empty() && !tag.contains('.')).then(|| type_name_child(structs_package(), tag))
}

/// The declaration of the forward-declared struct class `tag`.
pub fn struct_class(tag: &str) -> Arc<LibraryType> {
    let opaque = "kotlinx/cinterop/COpaque";
    let mut shape = LibraryType::declaration_header();
    shape.is_kotlin = true;
    shape.declaration_name = Some(ClassifierDeclarationName::TopLevel {
        package: structs_package(),
        name: tag.into(),
    });
    shape.kind = TypeKind::Class;
    shape.inheritance = ClassifierInheritance {
        is_abstract: false,
        is_extensible: false,
        has_no_arg_constructor: false,
    };
    shape.supertypes = vec![type_name(opaque)].into();
    shape.supertype_templates = vec![Ty::obj(opaque)];
    Arc::new(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_struct_in_cnames_is_a_class() {
        assert_eq!(
            struct_class_named("cnames.structs.__dirstream"),
            Some(type_name("cnames/structs/__dirstream"))
        );
        assert_eq!(struct_class_named("objcnames.classes.NSObject"), None);
        assert_eq!(struct_class_named("cnames.structs."), None);
        assert_eq!(struct_class_named("cnames.structs.a.b"), None);
    }

    #[test]
    fn a_forward_declared_struct_is_a_final_subclass_of_copaque() {
        let class = struct_class("__dirstream");
        assert_eq!(class.kind, TypeKind::Class);
        assert!(!class.inheritance.is_extensible);
        assert_eq!(
            class.supertypes.iter_ids().collect::<Vec<_>>(),
            [type_name("kotlinx/cinterop/COpaque")]
        );
    }
}
