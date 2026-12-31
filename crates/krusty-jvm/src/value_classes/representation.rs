//! Which value classes the JVM carries through its value-class box and carrier machinery.
//!
//! The IR's value-class table is semantic: it holds every checked value-class declaration,
//! including the ones the type model carries as a native scalar (the unsigned integers). The JVM
//! gives a native scalar a primitive slot and boxes it through its wrapper like any other scalar,
//! so the questions "box this through `box-impl`" and "unbox to the declared carrier" exclude it.
//! Callable naming does not ask these questions: kotlinc mangles by the semantic identity.

use super::Under;
use krusty::ir::IrFile;
use krusty::types::{Ty, TyKind, TypeName};

/// Whether the type model carries `classifier` as a native scalar rather than a class reference.
pub(super) fn has_native_carrier(classifier: TypeName) -> bool {
    Ty::obj_name(classifier).is_jvm_scalar()
}

/// Whether the JVM represents `classifier` as a value class with its own box and carrier.
pub(crate) fn is_boxed_value_class(ir: &IrFile, classifier: TypeName) -> bool {
    ir.is_value_class_name(classifier) && !has_native_carrier(classifier)
}

/// The declared underlying type of a value class the JVM boxes through its own `box-impl`.
pub(crate) fn boxed_value_class_underlying(ir: &IrFile, classifier: TypeName) -> Option<Ty> {
    if has_native_carrier(classifier) {
        return None;
    }
    ir.value_class_underlying_name(classifier)
}

/// Internal name → declared underlying of each value class this file declares, before recursive
/// value-class erasure. A generic underlying property carries its type parameter's declared upper
/// bound, read from the checked occurrence itself: `S<T : String>` carries `String`, while
/// `V<T : Int>` carries `int`. Keeping the unbound `TyParam` here would force an Object slot while
/// descriptor code specializes the same bound, leaving boxing and null guards inconsistent with the
/// emitted method descriptor. A nullable occurrence (`val x: T?`) keeps its `?` on that bound, as
/// kotlinc's `getUnderlyingType` keeps a nullable type parameter: `X<T : Any>(val x: T?)` carries
/// `Any?`, so `X?` is boxed.
pub(super) fn declared_underlyings(ir: &IrFile) -> krusty::value_classes::UnderlyingTypes {
    ir.classes
        .iter()
        .filter(|c| c.is_value)
        .filter_map(|c| {
            let field = c.fields.first()?;
            Some((
                c.fq_name,
                parameter_bound_underlying(field.ty).canonical_semantic(),
            ))
        })
        .collect()
}

/// `declared` with each type-parameter occurrence replaced by its upper bound, through a chain of
/// parameters bounded by parameters, keeping any `?` met on the way.
fn parameter_bound_underlying(declared: Ty) -> Ty {
    let mut nullable = declared.is_nullable();
    let mut current = declared.non_null();
    let mut seen = krusty::fx_hash::HashSet::default();
    while let TyKind::TyParam(name, bound) = current.kind() {
        assert!(
            seen.insert(name),
            "a checked type-parameter bound chain is acyclic"
        );
        nullable |= bound.is_nullable();
        current = bound.non_null();
    }
    if nullable {
        Ty::nullable(current)
    } else {
        current
    }
}

/// The carrier of a value class the JVM boxes through its own `box-impl`: its underlying erased as
/// the JVM erases it, through nested value classes but stopping at a nullable one the JVM keeps
/// boxed (`NZ1(val nz: Z?)` over `Z(val x: Int)` carries `Z`, not `int`).
pub(crate) fn boxed_value_class_carrier(ir: &IrFile, classifier: TypeName) -> Option<Ty> {
    if has_native_carrier(classifier) {
        return None;
    }
    let declarations = known_underlyings(ir);
    let underlying = *declarations.get(&classifier)?;
    Some(super::erase(&underlying, &declarations))
}

/// Whether a nullable occurrence of `classifier` stays boxed rather than reusing its carrier.
pub(crate) fn nullable_value_class_is_boxed(ir: &IrFile, classifier: TypeName) -> bool {
    !has_native_carrier(classifier) && nullable_is_boxed(classifier, &known_underlyings(ir))
}

/// The value-class box a default stub uses for a non-null type parameter with a scalar carrier.
pub(super) fn scalar_value_class_bound_box(parameter: Ty, under: &Under) -> Option<Ty> {
    if !parameter.is_ty_param() {
        return None;
    }
    let bound = super::member_names::value_class_bound_occurrence(parameter, under);
    let TyKind::Obj(classifier, _) = bound.kind() else {
        return None;
    };
    let carrier = krusty::jvm::physical_type::ir_ty_to_jvm(&erase(&bound, under));
    (!has_native_carrier(classifier) && carrier.is_jvm_scalar()).then_some(bound)
}

/// The corresponding box in a default stub whose provider is in another file or module.
pub(crate) fn provider_default_stub_value_class_box(ir: &IrFile, parameter: Ty) -> Option<Ty> {
    match parameter.kind() {
        TyKind::TyParam(..) => scalar_value_class_bound_box(parameter, &known_underlyings(ir)),
        TyKind::Obj(classifier, _) => boxed_value_class_carrier(ir, classifier)
            .filter(|carrier| carrier.is_nullable())
            .map(|_| parameter),
        _ => None,
    }
}
/// The declared underlying of every value class this IR knows: the file's own as
/// [`declared_underlyings`] reads them, then each external one as its checked facts declare it.
pub(super) fn known_underlyings(ir: &IrFile) -> krusty::value_classes::UnderlyingTypes {
    let mut declarations = declared_underlyings(ir);
    for name in ir.value_class_names() {
        if let (std::collections::hash_map::Entry::Vacant(entry), Some(declared)) = (
            declarations.entry(name),
            ir.value_class_underlying_name(name),
        ) {
            entry.insert(declared);
        }
    }
    declarations
}

/// A value class whose own name is a primitive-array classifier and whose declared carrier is an
/// array. The semantic name and the carrier are different JVM classes that share one descriptor
/// (`kotlin/UIntArray` and `int[]` are both `[I`). The rewrite map is the authority: a signed
/// primitive array is not in it, and a user value class over an array has a name that is not itself
/// a primitive-array classifier.
pub(super) fn primitive_array_value_class(
    classifier: TypeName,
    under: &krusty::value_classes::UnderlyingTypes,
) -> Option<(TypeName, Ty)> {
    krusty::types::prim_array_element(classifier)?;
    let carrier = under.get(&classifier).copied()?.non_null();
    carrier.is_array().then_some((classifier, carrier))
}

/// A value class whose carrier a JVM slot holds, and the adaptation between that carrier and the
/// class's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CarriedValueClass {
    pub(crate) class: TypeName,
    pub(crate) carrier: Ty,
    /// The slot's declared type admits `null`, which the carrier (`String?` of a nullable value
    /// class over `String`) and the box both hold as `null`.
    pub(crate) nullable: bool,
}

/// The value class a parameter or result declared `ty` holds as its carrier. `None` for any other
/// type, and for a nullable value class whose carrier has no room for its `null`, which stays the
/// box.
pub(crate) fn carried_value_class(ir: &IrFile, ty: Ty) -> Option<CarriedValueClass> {
    let class = ty.non_null().obj_internal()?;
    let under = known_underlyings(ir);
    if !under.contains_key(&class) {
        return None;
    }
    let carrier = erase(&ty, &under);
    (carrier != ty).then_some(CarriedValueClass {
        class,
        carrier,
        nullable: ty.is_nullable(),
    })
}

/// The JVM slot published for `ty` when erasure keeps the semantic name so element reads stay
/// unsigned. Publishing that name is the box (`is_boxed_vc` treats a physical stamp of the value
/// class as the box). `None` leaves the caller's existing publication in place.
pub(super) fn carrier_slot(ty: Ty, under: &krusty::value_classes::UnderlyingTypes) -> Option<Ty> {
    let name = ty.non_null().obj_internal()?;
    let (_, carrier) = primitive_array_value_class(name, under)?;
    Some(if ty.is_nullable() {
        Ty::nullable(carrier)
    } else {
        carrier
    })
}

/// Erase `t` through the value-class table. A primitive-array value class keeps its semantic name
/// so element reads stay unsigned; its JVM descriptor is already the carrier. Physical slots use
/// [`carrier_slot`] instead of this name.
pub(super) fn erase(t: &Ty, under: &krusty::value_classes::UnderlyingTypes) -> Ty {
    if let Some(name) = t.non_null().obj_internal() {
        if primitive_array_value_class(name, under).is_some() {
            return *t;
        }
    }
    krusty::value_classes::project_underlying(
        super::member_names::value_class_bound_occurrence(*t, under),
        under,
        &super::JvmUnderlyingProjection,
    )
}

/// The classfile name a recorded type operation asks `instanceof` or `checkcast` to use.
pub(crate) fn type_operation_internal_name(
    operation: krusty::ir::IrValueClassTypeOperation,
) -> String {
    match operation.role {
        krusty::ir::IrValueClassTypeRole::Box => {
            krusty::jvm::names::classfile_internal_name_of(operation.boxed_owner).to_string()
        }
        krusty::ir::IrValueClassTypeRole::Carrier => {
            krusty::jvm::names::type_descriptor(operation.carrier)
        }
    }
}

/// The JVM type an instance of `classifier` is held as in its own right: a value class the JVM
/// boxes is held as its carrier (an inner class's outer instance of `Z(val x: Int)` is an `int`),
/// any other class as a reference to it.
pub(crate) fn instance_representation(ir: &IrFile, classifier: TypeName) -> Ty {
    boxed_value_class_carrier(ir, classifier).unwrap_or_else(|| Ty::obj_name(classifier))
}

/// Whether the erased type occupies a JVM *reference* slot. A non-null Kotlin primitive class
/// (`kotlin/Int`, `kotlin/Boolean`, …) emits as a JVM primitive (`I`, `Z`, …), so it is NOT a
/// reference; its NULLABLE form is the boxed wrapper (`Integer`), which is. Everything else that is a
/// `Class` is a reference.
pub(super) fn is_ref(t: &Ty) -> bool {
    if t.is_nullable() {
        return true;
    }
    // A Kotlin type parameter always occupies an erased JVM reference slot, even when its upper
    // bound names a primitive-like Kotlin class. Treating `T` as non-reference loses the boxing
    // boundary in `Holder<T>(value: T)` and stores an unboxed value-class carrier as `Integer`
    // instead of the value class's boxed wrapper.
    if t.non_null().is_ty_param() {
        return true;
    }
    // A JVM scalar (`Int`/`Long`/… AND the unsigned `UInt`/`ULong`, which are unboxed primitives) is NOT a
    // reference. Check this FIRST — `kotlin_class_internal(UInt)` is "kotlin/UInt" but `unboxed_primitive`
    // only knows the signed wrappers, so the descriptor check below would misclassify it as a reference.
    if t.is_jvm_scalar() {
        return false;
    }
    // A FUNCTION type realizes as a `FunctionN` object and an array as its array class — both are
    // references with no `kotlin_class_internal`, and the `None => false` fallback below silently
    // stripped their `checkNotNullParameter` guards (kotlinc guards a `block: () -> Unit` like any
    // other non-null reference parameter).
    if t.is_fun() || t.is_array() {
        return true;
    }
    // `kotlin_class_internal` (not `obj_internal`): a bare `Ty::String` variant is a REFERENCE but has no
    // `obj_internal()` — treating it as a non-reference makes `nullable_is_boxed` think a `String`-backed
    // value class is primitive-like (`Str?` wrongly boxed instead of unboxed to `String?`).
    match t.kotlin_class_internal() {
        Some(fq_name) => Ty::obj_name(fq_name).unboxed_primitive().is_none(),
        None => false,
    }
}

/// Whether a NULLABLE value class `X?` is represented BOXED. Only true when its underlying erases to a
/// primitive (a primitive can't carry null, so `X?` keeps the boxed `X`). Over a reference underlying,
/// `X?` erases to that underlying reference — represented unboxed, exactly like a non-null `X`.
pub(super) fn nullable_is_boxed(x: TypeName, under: &Under) -> bool {
    // `X?` stays UNBOXED (its underlying reference carries null) only when the underlying is a NON-NULL
    // reference. Over a primitive (can't hold null) OR a NULLABLE reference (where `X(null)` and a `null`
    // `X?` would otherwise be indistinguishable), `X?` is the boxed `X`.
    under
        .get(&x)
        .map(|u| {
            !is_ref(&erase(u, under))
                || krusty::value_classes::nullable_value_requires_distinct_null(x, under)
        })
        .unwrap_or(false)
}

/// A NULLABLE value-class type `X?` (which stays boxed) → its internal name.
pub(super) fn boxed_vc(t: &Ty, under: &Under) -> Option<TypeName> {
    if t.is_nullable() {
        if let Some(fq_name) = t.non_null().obj_internal() {
            if under.contains_key(&fq_name) && nullable_is_boxed(fq_name, under) {
                return Some(fq_name);
            }
        }
    }
    None
}

pub(super) fn repr_of_ty(t: &Ty, under: &Under) -> super::Repr {
    // A type parameter bounded by a value class is that class's own occurrence.
    let t = super::member_names::value_class_bound_occurrence(*t, under);
    if let Some(fq_name) = t.non_null().obj_internal() {
        let nullable = t.is_nullable();
        if under.contains_key(&fq_name) {
            return if nullable && nullable_is_boxed(fq_name, under) {
                super::Repr::Boxed(fq_name)
            } else {
                super::Repr::Unboxed(fq_name)
            };
        }
    }
    super::Repr::NotVc
}

pub(super) fn target(t: &Ty, under: &Under) -> super::Target {
    // A type parameter bounded by a value class is that class's own occurrence.
    let t = super::member_names::value_class_bound_occurrence(*t, under);
    if let Some(fq_name) = t.non_null().obj_internal() {
        let nullable = t.is_nullable();
        if under.contains_key(&fq_name) {
            return if nullable && nullable_is_boxed(fq_name, under) {
                super::Target::Boxed
            } else {
                super::Target::UnboxedX(fq_name)
            };
        }
        if fq_name == krusty::types::wk::any() {
            return super::Target::Boxed;
        }
    }
    super::Target::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_native_scalar_value_class_is_semantic_but_not_boxed() {
        let uint = krusty::types::type_name("kotlin/UInt");
        let count = krusty::types::type_name("fixture/Count");
        let mut ir = IrFile::default();
        ir.insert_external_value_class_name(uint, Ty::Int);
        ir.insert_external_value_class_name(count, Ty::Int);

        assert_eq!(ir.value_class_underlying_name(uint), Some(Ty::Int));
        assert!(!is_boxed_value_class(&ir, uint));
        assert_eq!(boxed_value_class_underlying(&ir, uint), None);
        assert!(is_boxed_value_class(&ir, count));
        assert_eq!(boxed_value_class_underlying(&ir, count), Some(Ty::Int));
    }

    #[test]
    fn an_unsigned_array_publishes_its_carrier_and_keeps_two_classfile_names() {
        let array = krusty::types::type_name("kotlin/UIntArray");
        let carrier = Ty::obj("kotlin/IntArray");
        let mut under = krusty::value_classes::UnderlyingTypes::default();
        under.insert(array, carrier);
        assert_eq!(carrier_slot(Ty::obj_name(array), &under), Some(carrier));
        assert_eq!(
            carrier_slot(Ty::nullable(Ty::obj_name(array)), &under),
            Some(Ty::nullable(carrier))
        );
        assert_eq!(
            krusty::jvm::names::type_descriptor(Ty::obj_name(array)),
            krusty::jvm::names::type_descriptor(carrier)
        );
        let shared = (array, carrier);
        let operation = |role| krusty::ir::IrValueClassTypeOperation {
            boxed_owner: shared.0,
            carrier: shared.1,
            role,
        };
        assert_eq!(
            type_operation_internal_name(operation(krusty::ir::IrValueClassTypeRole::Box)),
            "kotlin/UIntArray"
        );
        assert_eq!(
            type_operation_internal_name(operation(krusty::ir::IrValueClassTypeRole::Carrier)),
            "[I"
        );
        assert!(
            primitive_array_value_class(krusty::types::type_name("kotlin/IntArray"), &under)
                .is_none()
        );
    }
}
