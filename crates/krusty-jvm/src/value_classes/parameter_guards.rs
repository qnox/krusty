//! The parameter entry guards that survive value-class realization.
//!
//! kotlinc's `ExpressionCodegen.generateNonNullAssertions` guards a parameter of a function it does
//! not consider private or synthetic when the parameter's type, with each value class unwrapped to
//! its carrier (`unboxInlineClass`), is non-null and its JVM type is not primitive.
//! [`crate::parameter_assertions`] records the declared contracts over semantic types. Once
//! each value class has a carrier, this module keeps the contracts that rule still admits, and
//! gives the static members this pass synthesizes (`constructor-impl`, the `-impl` statics) the
//! contracts of the declarations they realize.

use super::member_names::value_class_bound_occurrence;
use super::{
    erase, is_definitely_non_null_parameter, is_ref, jvm_tys, vc_underlying_nullable, Under,
};
use krusty::ir::{IrFunction, IrSecondaryCtor};
use krusty::types::{Ty, TyKind};

/// Whether a parameter declared as `declared` keeps its non-null contract on the JVM: it is still a
/// reference, and no value class it unwraps admits a null carrier (`X(val v: String?)`).
pub(super) fn carrier_keeps_guard(declared: &Ty, under: &Under) -> bool {
    occurrence_keeps_guard(&value_class_bound_occurrence(*declared, under), under)
}

/// [`carrier_keeps_guard`] for a type that is already the occurrence the parameter is represented
/// as: a type parameter bounded by a value class is that value class.
fn occurrence_keeps_guard(occurrence: &Ty, under: &Under) -> bool {
    let carrier = erase(occurrence, under);
    // `Unit` and `Nothing` are reference classes on the JVM (`kotlin/Unit`, `java/lang/Void`).
    (is_ref(&carrier) || matches!(carrier, Ty::Unit | Ty::Nothing))
        && !vc_underlying_nullable(occurrence, under)
}

fn names_value_class(occurrence: &Ty, under: &Under) -> bool {
    occurrence
        .non_null()
        .obj_internal()
        .is_some_and(|name| under.contains_key(&name))
}

/// Whether a parameter declared as `declared` loses its null-check: it is a value class (or a type
/// parameter bounded by one) whose carrier kotlinc leaves unguarded (`X(val v: Int?)`, a primitive
/// carrier).
fn declared_drops_guard(declared: &Ty, under: &Under) -> bool {
    let occurrence = value_class_bound_occurrence(*declared, under);
    names_value_class(&occurrence, under) && !occurrence_keeps_guard(&occurrence.non_null(), under)
}

/// Whether a physical parameter of type `parameter` holds a reference. A flexible `T!` parameter
/// holds its box whatever `T` is, so the guard a checked `EnhancedNullability` value carries stays.
fn holds_reference(parameter: &Ty) -> bool {
    parameter.is_platform_nullable()
        || is_definitely_non_null_parameter(*parameter)
        || jvm_tys(std::slice::from_ref(parameter))
            .into_iter()
            .next()
            .is_some_and(|physical| is_ref(&physical))
}

/// Whether a realized function loses the entry guard of the parameter now typed `physical` and
/// declared `declared`: its storage is no reference, or its declared value class unwraps to a
/// carrier kotlinc leaves unguarded.
pub(super) fn drops_guard(physical: Option<&Ty>, declared: Option<&Ty>, under: &Under) -> bool {
    let unguarded_value_class =
        declared.is_some_and(|declared| declared_drops_guard(declared, under));
    // `T & Any` is physically its parameter's boxed bound, even `Integer` for `T : Int?`, which
    // reads as the primitive it wraps.
    let definitely_non_null =
        declared.is_some_and(|declared| matches!(declared.kind(), TyKind::DefinitelyNotNull(_)));
    let reference = definitely_non_null || physical.is_some_and(holds_reference);
    !reference || unguarded_value_class
}

/// A value-class member realized as a static over its carrier takes that carrier as parameter 0.
/// The box already holds it, so kotlinc never guards it; the declared parameters keep their own
/// contracts one position later.
pub(super) fn prepend_carrier(function: &mut IrFunction, carrier: Ty) {
    function.params.insert(0, carrier);
    if !function.param_checks.is_empty() {
        function.param_checks.insert(0, None);
    }
}

/// A regular class's secondary constructor taking a value class is private in the class file and
/// reached through a public `DefaultConstructorMarker` overload. kotlinc decides the guards from
/// the declaration, which keeps its visibility, so the private constructor guards each parameter
/// whose value-class carrier keeps the contract; the marker overload guards none.
pub(super) fn retain_secondary_constructor_guards(
    constructor: &mut IrSecondaryCtor,
    under: &Under,
) {
    for (declared, check) in constructor
        .params
        .iter()
        .zip(constructor.param_checks.iter_mut())
    {
        let occurrence = value_class_bound_occurrence(*declared, under);
        if names_value_class(&occurrence, under) && !occurrence_keeps_guard(&occurrence, under) {
            *check = None;
        }
    }
}
