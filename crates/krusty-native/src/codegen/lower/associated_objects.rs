//! The rows `kotlin.reflect.findAssociatedObject` answers from (see `crate::associated_objects`).
//!
//! A class annotated with an annotation whose own class is annotated `@AssociatedObjectKey`, with
//! a class literal naming an `object` as its argument, associates that object with the class
//! under the annotation. The row names the two descriptors by address and the object by the
//! function that answers it, so building a row runs nothing and a lookup reads nothing but rows.

use cranelift_module::{DataDescription, Module};
use krusty::ir::ClassId;
use krusty::types::Ty;

use super::*;
use crate::associated_objects::{ASSOCIATED_OBJECTS_SECTION, ROW_SIZE};

impl FileLowering<'_> {
    /// Define one row for every associated object a class of this file declares.
    pub(super) fn define_associated_object_rows(&mut self) -> Result<(), Unsupported> {
        let mut rows = 0usize;
        for class in 0..self.ir.classes.len() as ClassId {
            if self.ir.classes[class as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit
            {
                continue;
            }
            for (key, object) in krusty::backend::associated_objects::associated_objects_of(
                self.ir,
                self.classifiers,
                class,
            ) {
                let owner = self.classes[class as usize].descriptor;
                let key = self.type_descriptor(Ty::obj_name(key))?.ok_or_else(|| {
                    declined!(
                        "an associated-object key `{}` without a class descriptor",
                        key.render()
                    )
                })?;
                let object = self.associated_object_getter(object)?;
                self.define_associated_object_row(rows, owner, key, object)?;
                rows += 1;
            }
        }
        Ok(())
    }

    /// The function answering the object `object` names: this file's getter, or the entry the
    /// declaring file exports.
    fn associated_object_getter(&mut self, object: Ty) -> Result<FuncId, Unsupported> {
        let name = object
            .obj_internal()
            .ok_or_else(|| declined!("an associated object that is not a class (`{object:?}`)"))?;
        let Some(class) = self.ir.class_id_by_name(name) else {
            let instance = krusty::backend::instance_links::InstanceEntry::Object(name);
            let Some(symbol) = self.dependency_instances.get(&instance) else {
                return Err(declined!(
                    "the associated object `{}`, which its declaring file does not expose",
                    name.render()
                ));
            };
            return self.import(symbol, &[], Ty::obj_name(name));
        };
        self.classes[class as usize]
            .singleton
            .map(|(_, getter)| getter)
            .ok_or_else(|| {
                declined!(
                    "the associated object `{}`, which is not an object declaration",
                    name.render()
                )
            })
    }

    fn define_associated_object_row(
        &mut self,
        number: usize,
        owner: DataId,
        key: DataId,
        object: FuncId,
    ) -> Result<(), Unsupported> {
        let name = format!("kt_associated_{number}");
        let id = self.declare_local_data(&name, false)?;
        let mut description = DataDescription::new();
        description.define(vec![0; ROW_SIZE as usize].into_boxed_slice());
        description.set_align(8);
        description.set_custom_section(ASSOCIATED_OBJECTS_SECTION);
        let owner = self.module.declare_data_in_data(owner, &mut description);
        description.write_data_addr(0, owner, 0);
        let key = self.module.declare_data_in_data(key, &mut description);
        description.write_data_addr(8, key, 0);
        let object = self.module.declare_func_in_data(object, &mut description);
        description.write_function_addr(16, object);
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining `{name}` ({error})"))?;
        Ok(())
    }
}
