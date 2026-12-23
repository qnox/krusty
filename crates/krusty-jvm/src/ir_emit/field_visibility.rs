//! The JVM access flags of a class's backing fields, where kotlinc publishes a field beyond
//! `private`, and of the default setter whose visibility a `lateinit` field shares.

use krusty::ir::IrClass;
use krusty::types::{type_name, TypeName, Visibility};

/// Is this property declared `@JvmField`? The annotation replaces the property's JVM realization
/// wholesale: kotlinc emits NO `getX()`/`setX()` for it and gives the backing field the PROPERTY's
/// declared visibility, so every read and write — inside the class and out — is a field access, and
/// the `@Metadata` record describes only the field.
///
/// Read off the resolved application rather than the spelling: `@JvmField` reaches the FIELD use
/// site by its own declared `@Target` (see `class_field_annotations`), so it is already interned
/// here under its exact identity, and an unrelated user annotation that happens to be spelled
/// `JvmField` resolves to a different one.
///
/// A companion is excluded here because the companion-storage pass hoists its field to the enclosing
/// classifier. A named object's `@JvmField`, by contrast, is a public static on that object class and
/// uses this rule together with the object's backend-selected static storage.
pub(super) fn is_jvm_field(c: &IrClass, property: &str) -> bool {
    !c.is_companion && c.property_has_jvm_field(property)
}

/// Whether a script class stores one of its template's constructor parameters in this field.
/// kotlinc publishes no nullability for the field or for the constructor parameter it stores. An
/// implicit receiver's field is an ordinary private one.
pub(super) fn is_script_parameter_field(c: &IrClass, field_index: usize) -> bool {
    let field_index = Some(field_index as u32);
    c.is_script
        && c.ctor_args.iter().any(|argument| {
            argument.is_field
                && argument.field_index == field_index
                && !matches!(
                    argument.provenance,
                    krusty::ir::IrCtorParameterProvenance::ScriptReceiver { .. }
                )
        })
        && c.properties
            .iter()
            .all(|property| property.backing_field != field_index)
}

/// The access a backing field publishes when it is not simply private: a `@JvmField` field takes
/// its property's visibility, and a `lateinit` one its setter's, since kotlinc exposes the field of
/// a `lateinit var` as the property's storage (`internal` has no JVM spelling and is public).
pub(super) fn jvm_field_visibility(c: &IrClass, field_index: usize) -> Option<u16> {
    let field = &c.fields[field_index];
    if is_script_parameter_field(c, field_index) {
        // kotlinc keeps a script's constructor parameters in package-private fields.
        return Some(0x0000);
    }
    let visibility = if is_jvm_field(c, &field.name) {
        c.properties
            .iter()
            .find(|declaration| declaration.name == field.name)?
            .visibility
    } else if field.is_lateinit() {
        let property = c
            .properties
            .iter()
            .find(|declaration| declaration.backing_field == Some(field_index as u32))?;
        property.setter_visibility
    } else {
        return None;
    };
    Some(match visibility {
        Visibility::Protected => 0x0004,
        Visibility::Private => 0x0002,
        _ => 0x0001,
    })
}

/// Whether `field_index` is the backing field of a `var` property, the fact kotlinc's field
/// signature mode follows.
pub(super) fn backs_var_property(c: &IrClass, field_index: usize) -> bool {
    c.properties
        .iter()
        .find(|declaration| declaration.backing_field == Some(field_index as u32))
        .is_some_and(|declaration| declaration.is_var)
}

/// A declared backing field's JVM access. Its visibility maps from the platform-neutral one: a
/// `private` field is `ACC_PRIVATE` (the default: Kotlin backing fields are reached via accessors)
/// and a non-private one `ACC_PUBLIC`, unless [`jvm_field_visibility`] publishes it otherwise.
/// Compiler-generated storage is `ACC_SYNTHETIC`, as kotlinc marks `$$delegate_N`.
pub(super) fn declared_field_access(c: &IrClass, field_index: usize, is_static: bool) -> u16 {
    let field = &c.fields[field_index];
    let annotations = c
        .properties
        .iter()
        .find(|declaration| declaration.backing_field == Some(field_index as u32))
        .map_or(&[][..], |declaration| &declaration.annotations[..]);
    jvm_field_visibility(c, field_index).unwrap_or(if field.is_private() { 0x0002 } else { 0x0001 })
        | if field.is_final() { 0x0010 } else { 0 }
        | if is_static { 0x0008 } else { 0 }
        | if field.is_compiler_generated() {
            0x1000
        } else {
            0
        }
        // An atomic's field is read and written atomically, which a JVM field is when volatile.
        | if field.is_atomic() { 0x0040 } else { 0 }
        | annotated_field_modifiers(annotations)
}

/// The field modifiers kotlinc's `computeFieldFlags` derives from the property's annotations:
/// `@Volatile` makes the backing field `ACC_VOLATILE` and `@Transient` `ACC_TRANSIENT`. The
/// application is a resolved identity, so `kotlin.concurrent.Volatile`, an alias of
/// `kotlin.jvm.Volatile` on the JVM, is the same annotation.
pub(super) fn annotated_field_modifiers(annotations: &[TypeName]) -> u16 {
    let volatile = type_name("kotlin/jvm/Volatile");
    let transient = type_name("kotlin/jvm/Transient");
    annotations.iter().fold(0, |modifiers, annotation| {
        if *annotation == volatile {
            modifiers | 0x0040
        } else if *annotation == transient {
            modifiers | 0x0080
        } else {
            modifiers
        }
    })
}

/// A default accessor's JVM access. Visibility is an exact checked declaration fact; the backend
/// only maps it to classfile flags. Private accessors remain final, while an open property lets a
/// public/protected accessor dispatch virtually.
pub(super) fn default_accessor_access(visibility: Visibility, overridable: bool) -> u16 {
    let access = match visibility {
        Visibility::Private => return 0x0012,
        Visibility::Protected => 0x0004,
        Visibility::Internal | Visibility::Public => 0x0001,
        Visibility::PackagePrivate => 0x0000,
    };
    if overridable {
        access
    } else {
        access | 0x0010
    }
}

/// Whether a backing field publishes a nullability annotation. The constructor prefix's fields (the
/// outer instance, lexical captures) and other compiler-generated storage (a `$$delegate_N`) are
/// the compiler's own, and kotlinc annotates no synthetic declaration. A `lateinit` field holds
/// null until assigned, so kotlinc's `AnnotationCodegen` leaves it unannotated too.
pub(super) fn publishes_field_nullability(c: &IrClass, field_index: usize) -> bool {
    let field = &c.fields[field_index];
    field_index >= super::captured_storage::constructor_prefix_fields(c)
        && !field.is_compiler_generated()
        && !field.is_lateinit()
        && !is_script_parameter_field(c, field_index)
}
