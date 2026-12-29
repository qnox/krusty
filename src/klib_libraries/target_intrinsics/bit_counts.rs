//! Native's bit-counting intrinsics, authenticated by their exact `kotlin` declarations.

use crate::libraries::{CompilerIntrinsic, ExternalCallableKind};
use crate::metadata::semantic::KotlinFunction;
use crate::types::{type_name, Ty};

use super::{exact_signature, exact_type, KlibIntrinsicShape};

/// The external `countLeadingZeroBits(value: Int): Int` and `(value: Long): Int` in `kotlin` that
/// the public `Int.countLeadingZeroBits()` and `Long.countLeadingZeroBits()` extensions call.
pub(super) fn count_leading_zero_bits(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    operand: Ty,
) -> Option<KlibIntrinsicShape> {
    let classifier = match operand {
        Ty::Int => "kotlin/Int",
        Ty::Long => "kotlin/Long",
        _ => return None,
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin"))
        && declaration.receiver.is_none()
        && exact_signature(declaration, classifier, "kotlin/Int"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::CountLeadingZeroBits { operand },
        kind: ExternalCallableKind::TopLevel,
        receiver: None,
        params: vec![operand],
        ret: Ty::Int,
    })
}

/// The external `Int.countOneBits()` and `Long.countOneBits()` extensions of `kotlin`: no
/// parameters, an `Int` result.
pub(super) fn count_one_bits(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    operand: Ty,
) -> Option<KlibIntrinsicShape> {
    let classifier = match operand {
        Ty::Int => "kotlin/Int",
        Ty::Long => "kotlin/Long",
        _ => return None,
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin"))
        && declaration.params.is_empty()
        && declaration
            .receiver
            .as_ref()
            .is_some_and(|receiver| exact_type(receiver, classifier))
        && exact_type(&declaration.ret, "kotlin/Int"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::CountOneBits { operand },
        kind: ExternalCallableKind::Extension,
        receiver: Some(operand),
        params: vec![operand],
        ret: Ty::Int,
    })
}

/// The one integral scalar both parameters of `declaration` are, when it answers `Boolean`.
pub(super) fn integral_scalar_pair(declaration: &KotlinFunction) -> Option<Ty> {
    let [first, second] = declaration.params.as_slice() else {
        return None;
    };
    if !exact_type(&declaration.ret, "kotlin/Boolean") {
        return None;
    }
    [
        ("kotlin/Byte", Ty::Byte),
        ("kotlin/Short", Ty::Short),
        ("kotlin/Int", Ty::Int),
        ("kotlin/Long", Ty::Long),
    ]
    .into_iter()
    .find_map(|(classifier, scalar)| {
        (exact_type(first, classifier) && exact_type(second, classifier)).then_some(scalar)
    })
}
