//! Annotation classes whose applications a serial descriptor records.

use crate::ir::IrFile;
use crate::plugins::PluginContext;
use crate::types::{type_name, TypeName};

use super::meta_serializable::META_SERIALIZABLE_FQ;

/// The meta-annotations that make an annotation class one of them.
pub(crate) fn serial_info_markers() -> [TypeName; 3] {
    [
        type_name("kotlinx/serialization/SerialInfo"),
        type_name("kotlinx/serialization/InheritableSerialInfo"),
        type_name(META_SERIALIZABLE_FQ),
    ]
}

/// Whether an annotation class annotated `meta` is a serial-info one.
pub(crate) fn is_serial_info_marker(meta: TypeName) -> bool {
    serial_info_markers().contains(&meta)
}

/// The serial-info annotation classes this file declares. kotlinc's plugin gives each, on a target
/// with Java annotations, a nested `$Impl` class that implements it for the runtime.
pub struct SerialInfoAnnotationClasses(pub Vec<TypeName>);

pub(super) fn record_declared(ir: &mut IrFile, ctx: &PluginContext) {
    let mut declared = serial_info_markers()
        .into_iter()
        .flat_map(|marker| ctx.classes_with(marker))
        .filter(|&class| ir.classes[class as usize].is_annotation)
        .collect::<Vec<_>>();
    declared.sort_unstable();
    declared.dedup();
    if !declared.is_empty() {
        let declared = declared
            .into_iter()
            .map(|class| ir.classes[class as usize].fq_name_id())
            .collect();
        ir.plugin_facts
            .record(SerialInfoAnnotationClasses(declared));
    }
}
