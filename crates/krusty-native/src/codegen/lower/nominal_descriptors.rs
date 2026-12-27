//! Runtime identities for dependency classifiers this program names but does not lay out.
//!
//! A check against a library classifier asks what its declaration identifies, whoever supplies the
//! objects: a class compiled from the library, or one the runtime provides under the same
//! qualified name. One builder derives the descriptor from the declaration alone, the same way for
//! every classifier, and the runtime treats a nominal descriptor as equal to any descriptor
//! publishing that qualified name. An interface is also a membership each implementor records, so
//! its descriptor is published by identity and conflicts with a physical one are reported.
//! Source descriptors and already-published physical ones take priority.

use super::*;
use krusty::libraries::{KlibClassIdentity, TypeKind};

fn address_box_symbol(identity: &KlibClassIdentity) -> String {
    let mut symbol = String::from("kt_klib_pointed_");
    for byte in krusty::backend::interface_identity::classifier_identity(identity) {
        use std::fmt::Write as _;
        write!(symbol, "{byte:02x}").expect("writing to String");
    }
    symbol
}

/// The symbol a carried pointed class's vtable is published under, derived from its descriptor's.
pub(super) fn pointed_vtable_symbol(descriptor_symbol: &str) -> String {
    format!("{descriptor_symbol}$vtable")
}

/// The bytes the runtime's address box occupies (`KAddressBox`): the object header and the address.
const ADDRESS_BOX_SIZE: u32 = 16;

fn descriptor_symbol(identity: &KlibClassIdentity) -> String {
    let mut symbol = String::from("kt_klib_nominal_");
    for byte in krusty::backend::interface_identity::classifier_identity(identity) {
        use std::fmt::Write as _;
        write!(symbol, "{byte:02x}").expect("writing to String");
    }
    symbol
}

impl FileLowering<'_> {
    /// The descriptor a class's library superclass puts on its chain: the runtime's own when the
    /// runtime makes objects of it, else the one derived from its declaration, else `Any`'s.
    pub(super) fn library_superclass_descriptor(
        &mut self,
        parent: TypeName,
    ) -> Result<DataId, Unsupported> {
        if let Some(symbol) = super::classifier_shapes::runtime_provided_descriptor(parent) {
            return self.import_data(symbol);
        }
        match self.nominal_descriptor(Ty::obj_name(parent))? {
            Some(descriptor) => Ok(descriptor),
            None => self.import_data("kt_type_any"),
        }
    }

    /// Called only after the source, published and built-in descriptor paths have been checked.
    pub(super) fn nominal_descriptor(&mut self, ty: Ty) -> Result<Option<DataId>, Unsupported> {
        let Some(name) = ty.obj_internal() else {
            return Ok(None);
        };
        // Any is the genuine erased bound, not a nominal type whose evidence was lost.
        if name == krusty::types::wk::any() {
            return Ok(None);
        }
        let Some(fact) = self.classifiers.classifier(name) else {
            return Ok(None);
        };
        if !matches!(
            fact.kind,
            TypeKind::Class | TypeKind::Interface | TypeKind::Annotation
        ) || fact.source
            || super::classifier_shapes::has_runtime_representation(self.classifiers, name)
        {
            return Ok(None);
        }
        // A carried pointed class no unit lays out wears the address-box descriptor built for it,
        // so a check against it names that one, not a second descriptor for the same classifier.
        if krusty::backend::address_carriers::native_pointed_carrier(self.classifiers, name)
            .is_some()
        {
            return self
                .address_box_descriptor(name)
                .map(|boxed| Some(boxed.descriptor));
        }
        let interface = fact.kind == TypeKind::Interface;
        let Some(identity) = fact.klib_identity.as_ref() else {
            if interface {
                return Err(
                    "a selected dependency interface without its KLIB declaration identity".into(),
                );
            }
            return Ok(None);
        };
        if let Some(descriptor) = self.nominal_descriptors.get(identity) {
            return Ok(Some(*descriptor));
        }
        let Some(names) =
            krusty::backend::class_names::published_classifier(self.classifiers, name)
        else {
            if interface {
                return Err(
                    "a selected dependency interface without its declaration name facts".into(),
                );
            }
            return Ok(None);
        };
        let (Some(qualified), Some(simple)) = (names.qualified, names.simple) else {
            if interface {
                return Err("a selected dependency interface without its names".into());
            }
            return Ok(None);
        };
        let symbol = descriptor_symbol(identity);
        // The shared immutable-data writer puts this in a COMDAT group: separate compilations may
        // both name the same external classifier without emitting its body.
        let descriptor = self.declare_reflection_object(Some(&symbol), &symbol)?;
        let mut bytes = vec![0; objects::ktype::SIZE];
        for (offset, value) in [
            (objects::ktype::NAME_LENGTH, qualified.len() as u32),
            (
                objects::ktype::QUALIFIED_NAME_LENGTH,
                qualified.len() as u32,
            ),
            (objects::ktype::SIMPLE_NAME_LENGTH, simple.len() as u32),
            (objects::ktype::CLASS_NAMES, 1), // non-local declaration
            (objects::ktype::NOMINAL, 1),
        ] {
            bytes[offset as usize..offset as usize + 4].copy_from_slice(&value.to_le_bytes());
        }
        let qualified_data = self.string_data(qualified.as_bytes())?;
        let simple_data = self.string_data(simple.as_bytes())?;
        let any = self.import_data("kt_type_any")?;
        self.define_reflection_object(
            descriptor,
            Some(&symbol),
            bytes,
            &[
                (objects::ktype::NAME, qualified_data),
                (objects::ktype::QUALIFIED_NAME, qualified_data),
                (objects::ktype::SIMPLE_NAME, simple_data),
                (objects::ktype::SUPER, any),
            ],
        )?;
        self.nominal_descriptors
            .insert(identity.clone(), descriptor);
        if interface {
            self.class_descriptors.push((identity.clone(), symbol));
        }
        Ok(Some(descriptor))
    }

    /// The symbol `class`'s vtable is published under when it is a carried pointed class, whose
    /// box a subclass's descriptor inherits the vtable of.
    pub(super) fn carried_pointed_vtable_symbol(&self, class: ClassId) -> Option<String> {
        let name = self.ir.classes[class as usize].fq_name;
        let (_, symbol) = self.classes[class as usize].published_descriptor.as_ref()?;
        krusty::backend::address_carriers::native_pointed_carrier(self.classifiers, name)?;
        Some(pointed_vtable_symbol(symbol))
    }

    /// The data a vtable is defined in: published under `symbol`, or local to this object.
    pub(super) fn declare_vtable_data(
        &mut self,
        symbol: Option<&str>,
        base: &str,
    ) -> Result<DataId, Unsupported> {
        let Some(symbol) = symbol else {
            return self.declare_local_data(&format!("kt_vtable_{base}"), false);
        };
        self.module
            .declare_data(symbol, Linkage::Hidden, false, false)
            .map_err(|error| declined!("declaring `{symbol}` ({error})"))
    }

    /// The type a box of the carried `kotlinx.cinterop.NativePointed` class `name` wears.
    ///
    /// Kotlin/Native allocates such an instance as an object of its own class holding the address.
    /// This target carries it as the address and boxes it as the runtime's address box, whose
    /// layout (the header, then the address) is that object's. A class some unit lays out wears
    /// its own descriptor. A class none lays out (`LongVarOf`, a cinterop struct) wears one this
    /// builds: it names the class and points at its superclass's descriptor, so a cast or `is`
    /// against any class on the chain answers as it does for the object Kotlin/Native allocates,
    /// and it dispatches through the vtable of the nearest laid-out superclass, which holds every
    /// member such a class inherits. One descriptor per class identity is shared by every
    /// compilation of the program, as the nominal descriptors are.
    pub(super) fn address_box_descriptor(
        &mut self,
        name: TypeName,
    ) -> Result<AddressBoxType, Unsupported> {
        if let Some(class) = self.ir.class_id_by_name(name) {
            let (_, symbol) = self.classes[class as usize]
                .published_descriptor
                .clone()
                .ok_or_else(|| declined!("a carried pointed class with no linkable descriptor"))?;
            let vtable = self.import_data(&pointed_vtable_symbol(&symbol))?;
            return Ok(AddressBoxType {
                descriptor: self.classes[class as usize].descriptor,
                vtable,
                vtable_length: self.model.layout(class).vtable.len() as u32,
            });
        }
        let fact = self
            .classifiers
            .classifier(name)
            .ok_or_else(|| declined!("a carried pointed class with no declaration facts"))?;
        let identity = fact
            .klib_identity
            .clone()
            .ok_or_else(|| declined!("a carried pointed class without its KLIB identity"))?;
        if let (Some(symbol), Some(laid_out)) = (
            self.laid_out
                .published_descriptor(&identity)?
                .map(str::to_owned),
            self.laid_out.get(name),
        ) {
            let vtable_length = laid_out.vtable.len() as u32;
            return Ok(AddressBoxType {
                descriptor: self.import_data(&symbol)?,
                vtable: self.import_data(&pointed_vtable_symbol(&symbol))?,
                vtable_length,
            });
        }
        if let Some(built) = self.address_box_descriptors.get(&identity) {
            return Ok(*built);
        }
        let (qualified, simple) =
            krusty::backend::class_names::published_classifier(self.classifiers, name)
                .and_then(|names| names.qualified.zip(names.simple))
                .ok_or_else(|| declined!("a carried pointed class without its declared names"))?;
        // The superclass is the declared supertype that is a class.
        let parent = fact
            .supertypes
            .iter()
            .copied()
            .find(|supertype| {
                self.classifiers
                    .classifier(*supertype)
                    .is_some_and(|fact| fact.kind == TypeKind::Class)
            })
            .ok_or_else(|| declined!("a carried pointed class with no declared superclass"))?;
        let parent = self.address_box_descriptor(parent)?;
        let symbol = address_box_symbol(&identity);
        let descriptor = self.declare_reflection_object(Some(&symbol), &symbol)?;
        let mut bytes = vec![0; objects::ktype::SIZE];
        for (offset, value) in [
            (objects::ktype::NAME_LENGTH, qualified.len() as u32),
            (
                objects::ktype::QUALIFIED_NAME_LENGTH,
                qualified.len() as u32,
            ),
            (objects::ktype::SIMPLE_NAME_LENGTH, simple.len() as u32),
            (objects::ktype::CLASS_NAMES, 1), // non-local declaration
            (objects::ktype::INSTANCE_SIZE, ADDRESS_BOX_SIZE),
            (objects::ktype::VTABLE_LENGTH, parent.vtable_length),
        ] {
            bytes[offset as usize..offset as usize + 4].copy_from_slice(&value.to_le_bytes());
        }
        let qualified_data = self.string_data(qualified.as_bytes())?;
        let simple_data = self.string_data(simple.as_bytes())?;
        self.define_reflection_object(
            descriptor,
            Some(&symbol),
            bytes,
            &[
                (objects::ktype::NAME, qualified_data),
                (objects::ktype::QUALIFIED_NAME, qualified_data),
                (objects::ktype::SIMPLE_NAME, simple_data),
                (objects::ktype::SUPER, parent.descriptor),
                (objects::ktype::VTABLE, parent.vtable),
            ],
        )?;
        let built = AddressBoxType {
            descriptor,
            vtable: parent.vtable,
            vtable_length: parent.vtable_length,
        };
        self.address_box_descriptors.insert(identity, built);
        Ok(built)
    }
}

/// What a box of a carried pointed class wears: its descriptor, and the vtable the descriptor
/// dispatches through with that table's length.
#[derive(Clone, Copy)]
pub(super) struct AddressBoxType {
    pub(super) descriptor: DataId,
    vtable: DataId,
    vtable_length: u32,
}
