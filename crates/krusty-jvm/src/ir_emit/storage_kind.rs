//! How the JVM lays out an object-like classifier's properties: as `static` fields on the class
//! itself (a named object, an interface's companion) or as per-instance fields.

use super::*;

/// kotlinc realizes a NAMED `object` declaration's property backing fields as STATIC fields on the
/// object class: accessors read/write `getstatic`/`putstatic`, initializers run in `<clinit>` after
/// the `INSTANCE` store, and `<init>` is a bare `super()` call. Companions hoist their fields to the
/// OUTER class instead (not modeled yet), and local/anonymous objects keep instance fields.
pub(super) fn object_static_storage(c: &IrClass) -> bool {
    c.is_object && !c.is_companion && !c.is_local_class && !c.is_enum_entry
}

/// Kotlin interfaces and annotation classes are both JVM interfaces. Common IR keeps their source
/// kinds distinct because annotation construction and validation differ; JVM storage decisions use
/// this combined target classification.
pub(super) fn is_jvm_interface(c: &IrClass) -> bool {
    c.is_interface || c.is_annotation
}

pub(super) fn declared_jvm_interface(ir: &IrFile, owner: TypeName) -> bool {
    ir.classes
        .iter()
        .any(|class| class.fq_name_id() == owner && is_jvm_interface(class))
}

/// A companion of an INTERFACE uses OBJECT-style static storage (kotlinc's interface-companion
/// layout): its instance lives in a `static final $$INSTANCE` on the companion itself, and its
/// properties back `static` fields there. A public or internal `const val` is also copied onto the
/// interface as `public static final` (the only field shape an interface admits). A private const
/// cannot be an interface field, so it stays on the companion only. The interface's `Companion`
/// field aliases `$$INSTANCE`.
pub(super) fn companion_of_interface(ir: &IrFile, c: &IrClass) -> bool {
    if !c.is_companion {
        return false;
    }
    ir.classes.iter().any(|candidate| {
        is_jvm_interface(candidate) && candidate.companion_class == Some(c.fq_name)
    })
}

/// [`object_static_storage`] plus the interface-companion case — the storage rule emission keys on.
pub(super) fn static_storage(ir: &IrFile, c: &IrClass) -> bool {
    object_static_storage(c) || companion_of_interface(ir, c)
}

/// Whether a class's property/init-block initializer runs in `<clinit>` rather than `<init>`:
/// companions and named objects run static initializers, while ordinary classes, anonymous
/// objects, and enum entries run instance initializers.
pub(crate) fn has_static_class_initializer(c: &IrClass) -> bool {
    c.is_companion || object_static_storage(c)
}

/// Whether field `field_index` of `c` is a static field. A named object's property backing fields
/// are static, but an interface delegate (`$$delegate_N`) stays a per-instance field the
/// constructor stores, as in kotlinc.
pub(super) fn field_in_static_storage(ir: &IrFile, c: &IrClass, field_index: usize) -> bool {
    static_storage(ir, c) && !c.fields[field_index].is_interface_delegate()
}
