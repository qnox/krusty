//! JVM representation facts shared by default-stub realization and emission.
//!
//! A primitive-bounded Kotlin type parameter has two physical forms at this boundary: its real
//! method uses the primitive bound, and its `$default` stub uses the corresponding JDK wrapper when
//! the parameter has a default. kotlinc's stub takes a parameter without one as the primitive:
//! `fun <C : Char> f(a: C, b: C = a)` gives `f$default(char, Character, int, Object)`.

use krusty::ir::IrFile;
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::{Ty, TyKind};

/// Record, with the parameters each `$default` stub takes boxed, every defaulted one that is a
/// primitive-bounded type parameter, as its JDK wrapper.
pub(super) fn record_defaulted_primitive_bounds(ir: &mut IrFile) {
    let mut boxed = Vec::new();
    for (&function, parameters) in &ir.fn_params {
        let Some(defaults) = &parameters.defaults else {
            continue;
        };
        let declaration = &ir.functions[function as usize];
        // The defaults are recorded before a value class's member becomes static over its
        // receiver.
        let receiver =
            usize::from(declaration.is_static && declaration.dispatch_receiver.is_some());
        let defaulted = (0..declaration.params.len())
            .filter(|&index| {
                index
                    .checked_sub(receiver)
                    .and_then(|index| defaults.get(index))
                    .is_some_and(Option::is_some)
            })
            .collect::<Vec<_>>();
        for (index, wrapper) in defaulted_primitive_bounds(&declaration.params, &defaulted) {
            boxed.push((function, index, wrapper));
        }
    }
    for (function, index, wrapper) in boxed {
        ir.default_stub_boxed_params
            .entry(function)
            .or_default()
            .push((index, wrapper));
    }
}

/// Each of the `defaulted` positions of `parameters` that is a primitive-bounded type parameter,
/// with the JDK wrapper the `$default` stub takes it as.
pub(super) fn defaulted_primitive_bounds(
    parameters: &[Ty],
    defaulted: &[usize],
) -> Vec<(usize, Ty)> {
    defaulted
        .iter()
        .filter_map(|&index| {
            let (_, wrapper) = primitive_bounded_type_parameter(*parameters.get(index)?)?;
            Some((index, wrapper))
        })
        .collect()
}

/// The physical positions of `function`'s defaulted parameters that are a non-null type parameter
/// bounded by a value class over a JVM primitive, each with that value class. kotlinc's `$default`
/// stub takes such a parameter as the value class's box, where the real method takes the carrier,
/// exactly as a primitive-bounded one takes the JDK wrapper. A reference-carried value-class bound
/// erases to that reference on both.
pub(super) fn defaulted_value_class_bounds(ir: &IrFile, function: u32) -> Vec<(usize, Ty)> {
    let Some(defaults) = ir
        .fn_params
        .get(&function)
        .and_then(|parameters| parameters.defaults.as_ref())
    else {
        return Vec::new();
    };
    let declaration = &ir.functions[function as usize];
    let receivers = usize::from(declaration.is_static && declaration.dispatch_receiver.is_some())
        + usize::from(ir.extension_receiver_fns.contains(&function));
    declaration
        .params
        .iter()
        .enumerate()
        .filter(|&(index, _)| {
            index
                .checked_sub(receivers)
                .and_then(|index| defaults.get(index))
                .is_some_and(Option::is_some)
        })
        .filter_map(|(index, &parameter)| {
            primitive_carried_value_class_bound(ir, parameter).map(|bound| (index, bound))
        })
        .collect()
}

/// [`defaulted_value_class_bounds`] of every function of the module, as `(function, position,
/// value class)`.
pub(super) fn module_defaulted_value_class_bounds(ir: &IrFile) -> Vec<(u32, usize, Ty)> {
    (0..ir.functions.len() as u32)
        .flat_map(|function| {
            defaulted_value_class_bounds(ir, function)
                .into_iter()
                .map(move |(position, bound)| (function, position, bound))
        })
        .collect()
}

/// The value class a non-null type parameter is bounded by, along its bound chain, when its carrier
/// is a JVM primitive.
pub(super) fn primitive_carried_value_class_bound(ir: &IrFile, declared: Ty) -> Option<Ty> {
    if declared.is_nullable() {
        return None;
    }
    let mut bound = declared;
    let mut seen = Vec::new();
    while let TyKind::TyParam(name, next) = bound.kind() {
        if seen.contains(&name) {
            return None;
        }
        seen.push(name);
        bound = next;
    }
    if !matches!(declared.kind(), TyKind::TyParam(..)) || bound.is_nullable() {
        return None;
    }
    let TyKind::Obj(classifier, _) = bound.kind() else {
        return None;
    };
    let carrier = crate::value_classes::boxed_value_class_carrier(ir, classifier)?;
    primitive_wrapper(ir_ty_to_jvm(&carrier)).map(|_| bound)
}

/// Whether a `$default` stub takes a defaulted parameter of type `parameter` as its box: a non-null
/// value class whose carrier can hold `null`, so the stub's placeholder stays distinct from a
/// supplied value. A sibling-file or dependency declaration follows the rule a same-file one records.
pub(super) fn default_stub_takes_box(ir: &IrFile, parameter: Ty) -> bool {
    let TyKind::Obj(classifier, _) = parameter.kind() else {
        return false;
    };
    crate::value_classes::boxed_value_class_carrier(ir, classifier)
        .is_some_and(|carrier| carrier.is_nullable())
}

/// `(primitive, JDK wrapper)` when `declared` is a non-null type parameter bounded by a JVM
/// primitive.
pub(super) fn primitive_bounded_type_parameter(declared: Ty) -> Option<(Ty, Ty)> {
    let TyKind::TyParam(_, bound) = declared.non_null().kind() else {
        return None;
    };
    if declared.is_nullable() {
        return None;
    }
    let primitive = ir_ty_to_jvm(&bound);
    primitive_wrapper(primitive).map(|wrapper| (primitive, wrapper))
}

pub(super) fn primitive_wrapper(primitive: Ty) -> Option<Ty> {
    let internal = match primitive {
        Ty::Boolean => "java/lang/Boolean",
        Ty::Byte => "java/lang/Byte",
        Ty::Short => "java/lang/Short",
        Ty::Char => "java/lang/Character",
        Ty::Int => "java/lang/Integer",
        Ty::Long => "java/lang/Long",
        Ty::Float => "java/lang/Float",
        Ty::Double => "java/lang/Double",
        _ => return None,
    };
    Some(Ty::obj(internal))
}

pub(super) fn primitive_unbox_method(primitive: Ty) -> Option<&'static str> {
    match primitive {
        Ty::Boolean => Some("booleanValue"),
        Ty::Byte => Some("byteValue"),
        Ty::Short => Some("shortValue"),
        Ty::Char => Some("charValue"),
        Ty::Int => Some("intValue"),
        Ty::Long => Some("longValue"),
        Ty::Float => Some("floatValue"),
        Ty::Double => Some("doubleValue"),
        _ => None,
    }
}
