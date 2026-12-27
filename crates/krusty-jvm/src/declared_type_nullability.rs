//! kotlinc's nullability annotation for one declared Kotlin type.
//!
//! `AnnotationCodegen` classifies the declared type of a field, accessor, parameter or result:
//! a bare type parameter with any bound that admits null (`<T>`, `<T : Cargo?>`,
//! `<A : Cargo?, B : A>`, `where T : Cargo, T : Marker?`) and a platform type carry no annotation, a marked `T?` is `@Nullable`,
//! and every other reference type is `@NotNull` — a non-null bound `<T : Cargo>` and a
//! definitely-non-null `T & Any` included. The occurrence answers: source `T & Any` tightens its
//! own bound, so the declaring class's bound for `T` is not the question.
//!
//! Every emitter that annotates a declared position asks here; whether the position is a JVM
//! reference at all is its physical descriptor's question, not this one.

use krusty::fx_hash::HashSet;
use krusty::ir::IrFile;
use krusty::types::{Ty, TyKind};

const NOT_NULL: &str = "Lorg/jetbrains/annotations/NotNull;";
const NULLABLE: &str = "Lorg/jetbrains/annotations/Nullable;";

/// The classification of a declared reference type: `0` = unannotated, `1` = `@NotNull`,
/// `2` = `@Nullable`.
pub(super) fn declared_reference_nullability(ir: &IrFile, declared: Ty) -> u8 {
    match declared.kind() {
        TyKind::PlatformNullable(_) => 0,
        TyKind::Nullable(_) => 2,
        TyKind::TyParam(..) if admits_null_by_some_bound(ir, declared) => 0,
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
pub(super) fn declared_nullability_kind(ir: &IrFile, declared: Ty, physical: Ty) -> u8 {
    let descriptor = krusty::jvm::names::type_descriptor(physical);
    if !(descriptor.starts_with('L') || descriptor.starts_with('[')) {
        return 0;
    }
    declared_reference_nullability(ir, declared)
}

/// The annotation on a position declared `declared` whose physical JVM type is `physical`: none
/// unless `physical` is a reference.
pub(super) fn declared_annotation(ir: &IrFile, declared: Ty, physical: Ty) -> Option<&'static str> {
    nullability_annotation(declared_nullability_kind(ir, declared, physical))
}

/// Whether `declared` is a bare type parameter left unannotated because it admits null.
pub(super) fn is_unannotated_type_parameter(ir: &IrFile, declared: Ty) -> bool {
    declared.is_ty_param() && declared_reference_nullability(ir, declared) == 0
}

/// kotlinc's `isNullable` for a type parameter: a type parameter admits `null` when any one of
/// its declared bounds does, even beside a bound that rejects it (`where T : K, T : A?`).
/// Kotlin's own typing takes all bounds together, so only the guard and the nullability annotation read them this
/// way.
pub(super) fn admits_null_by_some_bound(ir: &IrFile, ty: Ty) -> bool {
    fn walk(ir: &IrFile, ty: Ty, seen: &mut HashSet<Ty>) -> bool {
        match ty.kind() {
            TyKind::TyParam(name, bound) if seen.insert(ty) => {
                match ir.type_parameter_declaration(name) {
                    // An occurrence bound other than the declared one was tightened by the
                    // occurrence itself (`T & Any`), which then decides alone.
                    Some(declaration)
                        if declaration
                            .bounds
                            .first()
                            .is_some_and(|&(first, _)| first == bound) =>
                    {
                        declaration
                            .bounds
                            .iter()
                            .any(|&(bound, _)| walk(ir, bound, seen))
                    }
                    _ => walk(ir, bound, seen),
                }
            }
            _ => ty.upper_bound_admits_null(),
        }
    }
    walk(ir, ty, &mut HashSet::default())
}
