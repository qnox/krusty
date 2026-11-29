//! JVM realization of `companion { … }` block members, which are static members of the class
//! that declares the block.
//!
//! A block function is a `public static final` method of the class; a block property is a static
//! field of the class behind `public static` accessors, laid out exactly like a top-level property
//! on its facade. Both are recorded in the class's `@Metadata` with the companion flag. Field
//! storage and initialization are [`static_fields`]'s; this module owns only what distinguishes a
//! block member.

use super::*;
use krusty::ir::IrStaticAccessor;
use krusty::jvm::names::type_descriptor;
use krusty::metadata::class_builder::{JvmFieldSignature, JvmPropertySignature};

/// Whether static `index` is block-property storage, whose field is private behind its accessors
/// exactly as a top-level property's is on the facade; only a `const` keeps its declared
/// visibility.
pub(super) fn storage_is_private(ir: &IrFile, index: u32) -> bool {
    ir.companion_blocks.is_storage(index) && !ir.statics[index as usize].is_const
}

/// Whether other classes read block property `index` through its class's compiler-default
/// public `getX` (see `SourceOrderedMember::StaticDefaultAccessor`).
pub(super) fn getter_owned(ir: &IrFile, index: u32) -> bool {
    ir.companion_blocks.is_storage(index) && ir.has_jvm_default_static_getter(index)
}

/// Whether other classes write block property `index` through its class's compiler-default
/// public `setX`; each accessor is decided on its own.
pub(super) fn setter_owned(ir: &IrFile, index: u32) -> bool {
    ir.companion_blocks.is_storage(index) && ir.has_jvm_default_static_setter(index)
}

/// How the JVM realizes block property `property` (`@Metadata`'s property signature): its static
/// storage behind public static accessors, exactly as a top-level property's on its facade.
pub(super) fn property_signature(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    property: &krusty::ir::IrCompanionBlockProperty,
) -> JvmPropertySignature {
    let local_classifiers = krusty::metadata::local_classifiers::names(ir);
    let accessor_sig = |fid: u32| {
        ir.functions.get(fid as usize).map(|function| {
            (
                function.name.clone(),
                ir_method_desc(&function.params, &function.ret),
            )
        })
    };
    let storage_index = property.storage;
    let storage = property
        .storage
        .map(|storage| &ir.statics[storage as usize]);
    let default_getter = || {
        (
            storage_index.map_or_else(
                || property_getter_name(&property.name),
                |storage| ir.jvm_static_getter_name(storage),
            ),
            format!("(){}", type_descriptor(property.ty)),
        )
    };
    let default_setter = || {
        (
            storage_index.map_or_else(
                || property_setter_name(&property.name),
                |storage| ir.jvm_static_setter_name(storage),
            ),
            format!("({})V", type_descriptor(property.ty)),
        )
    };
    // A `@JvmField` property's field is its whole JVM surface: it has no accessors to record.
    let accessors = !property.visibility.is_private()
        && !storage_index.is_some_and(|storage| ir.is_jvm_field_static(storage));
    JvmPropertySignature {
        getter: (!property.is_const && accessors)
            .then(|| {
                property
                    .getter
                    .map_or_else(|| Some(default_getter()), accessor_sig)
            })
            .flatten(),
        // A bodiless `private set` leaves the default setter private, so it is never generated
        // (its storage records the setter `Absent`) and has no signature.
        setter: (property.is_var && accessors)
            .then(|| match property.setter {
                Some(setter) => accessor_sig(setter),
                None => storage
                    .is_some_and(|storage| storage.accessors.setter == IrStaticAccessor::Default)
                    .then(default_setter),
            })
            .flatten(),
        field: property
            .storage
            .zip(storage)
            .map(|(index, storage)| JvmFieldSignature {
                // A delegated property's storage is its `x$delegate` field, which the record names.
                name: Some(ir.static_field_jvm_name(index).to_string())
                    .filter(|physical| *physical != property.name),
                desc: Some(type_descriptor(storage.ty)).filter(|physical| {
                    super::super::metadata_method_signatures::requires_field_signature(
                        property.ty,
                        physical,
                        &local_classifiers,
                    )
                }),
            }),
        synthetic_method: property_marker_signature(ir, class, property.source_order),
        delegate_method: None,
        moved_from_interface_companion: false,
    }
}
