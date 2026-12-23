//! kotlinc's nullability annotation for one declared Kotlin type.
//!
//! `AnnotationCodegen` classifies the declared type of a field, accessor, parameter or result:
//! a bare type parameter whose upper-bound chain admits null (`<T>`, `<T : Cargo?>`,
//! `<A : Cargo?, B : A>`) and a platform type carry no annotation, a marked `T?` is `@Nullable`,
//! and every other reference type is `@NotNull` — a non-null bound `<T : Cargo>` and a
//! definitely-non-null `T & Any` included. The occurrence answers: source `T & Any` tightens its
//! own bound, so the declaring class's bound for `T` is not the question.
//!
//! Every emitter that annotates a declared position asks here; whether the position is a JVM
//! reference at all is its physical descriptor's question, not this one.

use krusty::types::{Ty, TyKind};

const NOT_NULL: &str = "Lorg/jetbrains/annotations/NotNull;";
const NULLABLE: &str = "Lorg/jetbrains/annotations/Nullable;";

/// The classification of a declared reference type: `0` = unannotated, `1` = `@NotNull`,
/// `2` = `@Nullable`.
pub(super) fn declared_reference_nullability(declared: Ty) -> u8 {
    match declared.kind() {
        TyKind::PlatformNullable(_) => 0,
        TyKind::Nullable(_) => 2,
        TyKind::TyParam(..) if declared.upper_bound_admits_null() => 0,
        _ => 1,
    }
}

/// The annotation descriptor a [`declared_reference_nullability`] kind selects.
pub(super) fn nullability_annotation(kind: u8) -> Option<&'static str> {
    match kind {
        1 => Some(NOT_NULL),
        2 => Some(NULLABLE),
        _ => None,
    }
}

/// The nullability kind (`0` = unannotated, `1` = `@NotNull`, `2` = `@Nullable`) on a
/// position declared `declared` whose physical JVM type is `physical`: `0` unless `physical` is
/// a reference.
pub(super) fn declared_nullability_kind(declared: Ty, physical: Ty) -> u8 {
    let descriptor = krusty::jvm::names::type_descriptor(physical);
    if !(descriptor.starts_with('L') || descriptor.starts_with('[')) {
        return 0;
    }
    declared_reference_nullability(declared)
}

/// The annotation on a position declared `declared` whose physical JVM type is `physical`: none
/// unless `physical` is a reference.
pub(super) fn declared_annotation(declared: Ty, physical: Ty) -> Option<&'static str> {
    nullability_annotation(declared_nullability_kind(declared, physical))
}

/// Whether `declared` is a bare type parameter left unannotated because it admits null.
pub(super) fn is_unannotated_type_parameter(declared: Ty) -> bool {
    declared.is_ty_param() && declared_reference_nullability(declared) == 0
}
