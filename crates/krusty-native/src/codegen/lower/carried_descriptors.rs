//! The box of a class Kotlin/Native carries as the address it stands for.
//!
//! A cinterop struct (`NativePointed` and its subclasses) is the address of the memory it names
//! wherever its position knows the class. Where it does not (a type parameter, `Any`, an interface)
//! the address needs an object, which answers `is` and casts as the class does. The runtime's
//! address box is that object; what it lacks is the class's descriptor. The descriptor is derived
//! from the declaration alone: its names, its superclass chain (each superclass the same kind of
//! carried class, ending at `Any`) and the members of the nearest class on that chain a unit laid
//! out. It is published by identity, in a COMDAT group, so every object boxing the class names one
//! descriptor.
//!
//! The chain ends at the class the program lays out: `NativePointed` is a value-style class whose
//! members a library body calls on a boxed receiver through bridge slots of the box's vtable. The
//! box of a subclass is that class's box under a subclass's names, so its descriptor points at the
//! laid-out descriptor as its superclass and carries the laid-out vtable, bridges included; a
//! descriptor with `Any`'s slots alone would send such a call to whatever follows the table.

use super::*;
use krusty::libraries::KlibClassIdentity;

/// `sizeof(KAddressBox)`: the object header and the address.
const ADDRESS_BOX_SIZE: u32 = 16;

fn descriptor_symbol(identity: &KlibClassIdentity) -> String {
    let mut symbol = String::from("kt_klib_carried_");
    for byte in krusty::backend::interface_identity::classifier_identity(identity) {
        use std::fmt::Write as _;
        write!(symbol, "{byte:02x}").expect("writing to String");
    }
    symbol
}

impl FileLowering<'_> {
    /// The descriptor of a box of carried class `class`, whose superclass chain it also defines.
    pub(super) fn carried_class_descriptor(
        &mut self,
        class: TypeName,
    ) -> Result<DataId, Unsupported> {
        if class == krusty::types::wk::any() {
            return self.import_data("kt_type_any");
        }
        // A class a unit lays out is its own descriptor: the box of its subclasses points at it.
        if let Some(laid_out) = self.ir.class_id_by_name(class) {
            return Ok(self.classes[laid_out as usize].descriptor);
        }
        if let Some(symbol) = self
            .laid_out
            .get(class)
            .map(|laid_out| laid_out.descriptor.clone())
        {
            return self.import_data(&symbol);
        }
        let Some(fact) = self.classifiers.classifier(class) else {
            return Err(declined!(
                "a boxed `{}` with no declaration",
                class.render().replace('/', ".")
            ));
        };
        let Some(identity) = fact.klib_identity.clone() else {
            return Err(declined!(
                "a boxed `{}` with no KLIB declaration identity",
                class.render().replace('/', ".")
            ));
        };
        if let Some(descriptor) = self.carried_descriptors.get(&identity) {
            return Ok(*descriptor);
        }
        let Some(names) =
            krusty::backend::class_names::published_classifier(self.classifiers, class)
        else {
            return Err(declined!(
                "a boxed `{}` without its declaration name facts",
                class.render().replace('/', ".")
            ));
        };
        let (Some(qualified), Some(simple)) = (names.qualified, names.simple) else {
            return Err(declined!(
                "a boxed `{}` without its names",
                class.render().replace('/', ".")
            ));
        };
        // The direct superclass: the one class among the declared supertypes. Interfaces of a
        // carried class are not part of its box.
        let superclass = fact
            .supertypes
            .iter()
            .copied()
            .find(|supertype| {
                self.classifiers
                    .classifier(*supertype)
                    .is_some_and(|fact| fact.kind == krusty::libraries::TypeKind::Class)
            })
            .unwrap_or_else(krusty::types::wk::any);
        let vtable = self.carried_class_table(superclass)?;
        let superclass = self.carried_class_descriptor(superclass)?;
        let symbol = descriptor_symbol(&identity);
        let descriptor = self.declare_reflection_object(Some(&symbol), &symbol)?;
        let mut bytes = vec![0; objects::ktype::SIZE];
        for (offset, value) in [
            (objects::ktype::NAME_LENGTH, qualified.len() as u32),
            (objects::ktype::INSTANCE_SIZE, ADDRESS_BOX_SIZE),
            (objects::ktype::VTABLE_LENGTH, vtable.len() as u32),
            (
                objects::ktype::QUALIFIED_NAME_LENGTH,
                qualified.len() as u32,
            ),
            (objects::ktype::SIMPLE_NAME_LENGTH, simple.len() as u32),
            (objects::ktype::CLASS_NAMES, 1), // non-local declaration
        ] {
            bytes[offset as usize..offset as usize + 4].copy_from_slice(&value.to_le_bytes());
        }
        let qualified_data = self.string_data(qualified.as_bytes())?;
        let simple_data = self.string_data(simple.as_bytes())?;
        let table = self.declare_local_data(&format!("{symbol}_vtable"), false)?;
        let mut contents = DataDescription::new();
        contents.define(vec![0; vtable.len() * 8].into_boxed_slice());
        contents.set_align(8);
        for (index, function) in vtable.iter().enumerate() {
            let func_ref = self.module.declare_func_in_data(*function, &mut contents);
            contents.write_function_addr(index as u32 * 8, func_ref);
        }
        self.module
            .define_data(table, &contents)
            .map_err(|error| format!("defining `{symbol}_vtable` ({error})"))?;
        self.define_reflection_object(
            descriptor,
            Some(&symbol),
            bytes,
            &[
                (objects::ktype::NAME, qualified_data),
                (objects::ktype::QUALIFIED_NAME, qualified_data),
                (objects::ktype::SIMPLE_NAME, simple_data),
                (objects::ktype::SUPER, superclass),
                (objects::ktype::VTABLE, table),
            ],
        )?;
        self.carried_descriptors.insert(identity, descriptor);
        Ok(descriptor)
    }

    /// The vtable of the nearest class on the chain from `class` up that a unit laid out, which a
    /// box of every class below it carries: that class's own entries, bridges included. A chain no
    /// unit lays out has only `Any`'s members.
    fn carried_class_table(&mut self, class: TypeName) -> Result<Vec<FuncId>, Unsupported> {
        if let Some(laid_out) = self.ir.class_id_by_name(class) {
            let layout = self.model.layout(laid_out).clone();
            return self.table_functions(&layout.vtable, layout.laid_out_superclass);
        }
        if let Some(entries) = self
            .laid_out
            .get(class)
            .map(|laid_out| laid_out.vtable.clone())
        {
            return entries
                .iter()
                .map(|entry| self.import_object_function(entry))
                .collect();
        }
        let superclass = self
            .classifiers
            .classifier(class)
            .and_then(|fact| {
                fact.supertypes.iter().copied().find(|supertype| {
                    self.classifiers
                        .classifier(*supertype)
                        .is_some_and(|fact| fact.kind == krusty::libraries::TypeKind::Class)
                })
            })
            .unwrap_or_else(krusty::types::wk::any);
        if superclass == krusty::types::wk::any() {
            return self.any_vtable();
        }
        self.carried_class_table(superclass)
    }
}
