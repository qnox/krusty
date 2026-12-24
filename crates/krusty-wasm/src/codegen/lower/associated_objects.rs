//! `kotlin.reflect.findAssociatedObject`: the object a class associates with itself under an
//! `@AssociatedObjectKey` annotation.
//!
//! The Wasm stdlib answers the lookup from a type id its own `KClass` implementation carries and
//! a getter function a module descriptor registers. This target's class tokens wrap the type
//! information records of `crate::class_tokens` instead, so it answers the stdlib's internal
//! `findAssociatedObject(klass, key)` itself, from the associations the classes of the module
//! declare: a class annotated with an annotation whose own class is `@AssociatedObjectKey`, with
//! a class literal naming an `object` as its argument. The stdlib body is not emitted.

use krusty::backend::DependencyCallableSignature;
use krusty::ir::AnnoValue;
use krusty::types::{wk, Ty, TypeName};

use super::*;
use crate::class_tokens::AssociatedObject;

/// Whether `signature` is the stdlib's internal `findAssociatedObject(klass, key)`.
pub(in crate::codegen) fn recognize(signature: DependencyCallableSignature<'_>) -> bool {
    signature.is_wasm_associated_object_lookup()
}

impl Body<'_> {
    /// `findAssociatedObject(klass, key)`: the object the module associates with the first class
    /// under the second, or null.
    pub(super) fn associated_object_lookup(
        &mut self,
        args: &[u32],
        ret: Ty,
    ) -> Result<(), Unsupported> {
        let [klass, key] = args else {
            return Err("an associated-object lookup with malformed operands".into());
        };
        let any = Ty::nullable(Ty::obj_name(wk::any()));
        self.value(*klass, any)?;
        self.value(*key, any)?;
        let lookup = self.runtime.class_tokens.associated_lookup(self.module);
        self.code.call(lookup);
        self.coerce_emitted_value(any, ret)
    }

    /// Register what every class this file declares associates with itself. The object is read
    /// the way any other use of it is, so a library object answers through its instance entry.
    pub(super) fn register_associated_objects(&mut self) -> Result<(), Unsupported> {
        for class in 0..self.ir.classes.len() as ClassId {
            if self.ir.classes[class as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit
            {
                continue;
            }
            for (key, object) in self.associated_objects_of(class) {
                let owner = self.type_info(self.ir.classes[class as usize].fq_name)?;
                let key = self.type_info(key)?;
                let getter = self.singleton_getter(object)?;
                self.runtime
                    .class_tokens
                    .register_associated_object(AssociatedObject { owner, key, getter });
            }
        }
        Ok(())
    }

    /// The `(annotation class, object class)` pairs a class's annotations associate with it, in
    /// declaration order: an application of an `@AssociatedObjectKey` annotation whose argument
    /// is a class literal.
    fn associated_objects_of(&self, class: ClassId) -> Vec<(TypeName, TypeName)> {
        self.ir.classes[class as usize]
            .applied_annotations
            .applications()
            .filter(|application| {
                self.classifiers
                    .classifier(application.internal)
                    .is_some_and(|annotation| {
                        annotation
                            .annotations
                            .iter()
                            .any(|meta| meta.annotation == wk::associated_object_key())
                    })
            })
            .filter_map(|application| match application.values.as_slice() {
                [(_, AnnoValue::Class(object))] => object
                    .obj_internal()
                    .map(|object| (application.internal, object)),
                _ => None,
            })
            .collect()
    }
}
