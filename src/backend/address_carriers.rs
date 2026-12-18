//! Kotlin/Native's pointer classes, which a program carries as the address they hold.
//!
//! `NativePtr` wraps a `NonNullNativePtr?` and `CPointer<T>` a `NonNullNativePtr`. Kotlin/Native
//! itself never lays either out: each travels as the machine address, and `0` is the null pointer.
//! They are declared as ordinary classes, so the declaration alone does not say so; the platform
//! standard library is where the contract lives. A class counts only when the exact KLIB module
//! `stdlib` declares it under its exact identity, so a user class of the same name is an ordinary
//! class. Each is then a value class of its declared single field to the backend, which projects
//! it to that field wherever its position knows the class, and boxes it nowhere it does not.

use super::BackendClassifierSource;
use crate::libraries::TypeKind;
use crate::types::{type_name, Ty, TypeName};

/// The standard library module that declares Kotlin/Native's pointer classes.
const PLATFORM_STDLIB: &str = "stdlib";

/// The address a pointer class wraps: the opaque, never-null word type the classes are built over.
const ADDRESS: &str = "kotlin/native/internal/NonNullNativePtr";

/// Each pointer class and whether its wrapped address may be `null` (the null pointer).
const CARRIERS: [(&str, bool); 2] = [
    ("kotlin/native/internal/NativePtr", true),
    ("kotlinx/cinterop/CPointer", false),
];

/// Whether `classifier` is one of the three classes that hold an address, by name alone: the two
/// pointer classes and the opaque address they wrap. A target that carries addresses never lays any
/// of them out. This is only the question a caller without the classifier's facts can ask; wherever
/// the facts are at hand, [`is_declared_address_class`] also requires the platform stdlib to have
/// declared the class.
pub fn is_address_class(classifier: TypeName) -> bool {
    classifier.matches(ADDRESS) || CARRIERS.iter().any(|(class, _)| classifier.matches(class))
}

/// Whether `classifier` is one of the address classes the exact KLIB module `stdlib` declares as
/// an ordinary class, so a user class of the same name is not.
pub fn is_declared_address_class(
    classifiers: &dyn BackendClassifierSource,
    classifier: TypeName,
) -> bool {
    is_address_class(classifier)
        && classifiers.classifier(classifier).is_some_and(|fact| {
            fact.kind == TypeKind::Class
                && fact
                    .klib_identity
                    .as_ref()
                    .is_some_and(|identity| identity.module == PLATFORM_STDLIB)
        })
}

/// The class every C struct, enum variable and other pointed value of Kotlin/Native's interop
/// extends. An instance is the address of the memory it stands for, never a heap object.
const NATIVE_POINTED: &str = "kotlinx/cinterop/NativePointed";

/// The address type `classifier` wraps when it is `kotlinx.cinterop.NativePointed` or one of its
/// subclasses (a cinterop struct class), as the platform stdlib declares the root. Kotlin/Native
/// never lays such an instance out: it is the address it stands for.
pub fn native_pointed_carrier(
    classifiers: &dyn BackendClassifierSource,
    classifier: TypeName,
) -> Option<Ty> {
    native_pointed_class(classifiers, classifier).map(|class| class.underlying)
}

/// [`native_pointed_carrier`], with the classes the class directly extends.
pub fn native_pointed_class(
    classifiers: &dyn BackendClassifierSource,
    classifier: TypeName,
) -> Option<super::value_classes::CarriedClass> {
    let root = type_name(NATIVE_POINTED);
    let declared_by_stdlib = |fact: &super::BackendClassifierFact| {
        fact.kind == TypeKind::Class
            && fact
                .klib_identity
                .as_ref()
                .is_some_and(|identity| identity.module == PLATFORM_STDLIB)
    };
    if !classifiers
        .classifier(root)
        .is_some_and(|fact| declared_by_stdlib(&fact))
    {
        return None;
    }
    let fact = classifiers.classifier(classifier)?;
    (fact.kind == TypeKind::Class
        && fact.value_underlying.is_none()
        && classifiers.is_subclassifier(classifier, root))
    .then(|| super::value_classes::CarriedClass {
        underlying: Ty::obj_name(type_name(ADDRESS)),
        ancestors: fact.supertypes.to_vec(),
    })
}

/// The pointer classes `classifiers` declares, each with the type of the address it wraps.
pub fn declarations(classifiers: &dyn BackendClassifierSource) -> Vec<(TypeName, Ty)> {
    let address = Ty::obj_name(type_name(ADDRESS));
    CARRIERS
        .into_iter()
        .filter_map(|(class, nullable)| {
            let class = type_name(class);
            let fact = classifiers.classifier(class)?;
            let identity = fact.klib_identity.as_ref()?;
            (identity.module == PLATFORM_STDLIB
                && fact.kind == TypeKind::Class
                && fact.value_underlying.is_none())
            .then(|| {
                (
                    class,
                    if nullable {
                        Ty::nullable(address)
                    } else {
                        address
                    },
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A source that declares no classifier at all, as a program whose own class shares a pointer
    /// class's name.
    struct NoClassifiers;

    impl BackendClassifierSource for NoClassifiers {
        fn classifier(&self, _: TypeName) -> Option<Arc<super::super::BackendClassifierFact>> {
            None
        }
    }

    #[test]
    fn a_pointer_class_must_be_declared_by_the_platform_stdlib() {
        let pointer = type_name("kotlinx/cinterop/CPointer");
        assert!(is_address_class(pointer));
        assert!(!is_declared_address_class(&NoClassifiers, pointer));
        assert!(!is_declared_address_class(
            &NoClassifiers,
            type_name("sample/Other")
        ));
    }
}
