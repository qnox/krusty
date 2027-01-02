//! Which objects a class associates with itself.
//!
//! A class annotated with an annotation whose own class is `@AssociatedObjectKey`, with a class
//! literal naming a class as its argument, associates that class's object with itself under the
//! annotation. Every target answers `findAssociatedObject` from these pairs and decides only how
//! to register them and how to look one up.

use crate::ir::{AnnoValue, ClassId, IrFile};
use crate::types::{wk, Ty, TypeName};

use super::BackendClassifierSource;

/// The `(annotation class, object class)` pairs the class `class` of `ir` declares, in
/// declaration order: an application of an `@AssociatedObjectKey` annotation whose argument is a
/// class literal. The object class is the literal's type; whether it is an object is the
/// target's to check where it reads the instance.
pub fn associated_objects_of(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    class: ClassId,
) -> Vec<(TypeName, Ty)> {
    ir.classes[class as usize]
        .applied_annotations
        .applications()
        .filter(|application| {
            classifiers
                .classifier(application.internal)
                .is_some_and(|annotation| {
                    annotation
                        .annotations
                        .iter()
                        .any(|meta| meta.annotation == wk::associated_object_key())
                })
        })
        .filter_map(|application| match application.values.as_slice() {
            [(_, AnnoValue::Class(object))] => Some((application.internal, *object)),
            _ => None,
        })
        .collect()
}
