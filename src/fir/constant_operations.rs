//! The builtin operations kotlinc's constant evaluator applies to constant values. Both the
//! constant-context evaluator (annotation arguments and `const val` initializers) and body folding
//! evaluate them here, so each operation has one definition; each caller keeps only its own rule
//! for when an operation is eligible.

use super::FirConstant;
use crate::kt_string::{KtString, KtStringBuf};
use crate::libraries::{LibConst, LibraryConst};
use crate::types::{ConstNumericOperation, Ty};

/// A library constant's value as checked FIR carries it: the constant's declared type decides how
/// its stored integer reads (a `Boolean`, a `Char`, or an unsigned value).
pub fn library_constant_value(constant: &LibraryConst) -> FirConstant {
    match &constant.value {
        LibConst::Int(value) => match constant.ty.non_null() {
            Ty::Boolean => FirConstant::Boolean(*value != 0),
            Ty::Char => FirConstant::Char(*value as u16),
            Ty::UInt | Ty::UByte | Ty::UShort => FirConstant::UInt(i64::from(*value as u32)),
            _ => FirConstant::Int(i64::from(*value)),
        },
        LibConst::Long(value) => match constant.ty.non_null() {
            Ty::ULong => FirConstant::ULong(*value),
            _ => FirConstant::Long(*value),
        },
        LibConst::Float(value) => FirConstant::Float(*value),
        LibConst::Double(value) => FirConstant::Double(*value),
        LibConst::Str(value) => FirConstant::String(value.clone()),
    }
}

/// Convert a checked-FIR scalar or string constant back to a `LibraryConst` of type `ty`, if
/// `value`'s representation matches `ty`.
pub(crate) fn fir_constant_to_library_const(value: FirConstant, ty: Ty) -> Option<LibraryConst> {
    let ty = ty.canonical_semantic();
    let lib_value = match (value, ty.non_null()) {
        (FirConstant::Boolean(value), Ty::Boolean) => LibConst::Int(i32::from(value)),
        (FirConstant::Char(value), Ty::Char) => LibConst::Int(i32::from(value)),
        (FirConstant::Int(value), Ty::Byte | Ty::Short | Ty::Int)
        | (FirConstant::UInt(value), Ty::UByte | Ty::UShort | Ty::UInt) => {
            LibConst::Int(value as i32)
        }
        (FirConstant::Long(value), Ty::Long) | (FirConstant::ULong(value), Ty::ULong) => {
            LibConst::Long(value)
        }
        (FirConstant::Float(value), Ty::Float) => LibConst::Float(value),
        (FirConstant::Double(value), Ty::Double) => LibConst::Double(value),
        (FirConstant::String(value), Ty::String) => LibConst::Str(value),
        _ => return None,
    };
    Some(LibraryConst {
        ty,
        value: lib_value,
    })
}

/// Increment or decrement a builtin numeric constant at its declared width.
pub(crate) fn numeric_step(value: &FirConstant, ty: Ty, delta: i8) -> Option<FirConstant> {
    Some(match (value, ty.non_null()) {
        (FirConstant::Char(value), Ty::Char) => {
            FirConstant::Char(value.wrapping_add_signed(i16::from(delta)))
        }
        (FirConstant::Int(value), Ty::Byte) => {
            FirConstant::Int(i64::from((*value as i8).wrapping_add(delta)))
        }
        (FirConstant::Int(value), Ty::Short) => {
            FirConstant::Int(i64::from((*value as i16).wrapping_add(i16::from(delta))))
        }
        (FirConstant::Int(value), Ty::Int) => {
            FirConstant::Int(i64::from((*value as i32).wrapping_add(i32::from(delta))))
        }
        (FirConstant::Long(value), Ty::Long) => {
            FirConstant::Long(value.wrapping_add(i64::from(delta)))
        }
        (FirConstant::UInt(value), Ty::UByte) => {
            FirConstant::UInt(i64::from((*value as u8).wrapping_add_signed(delta)))
        }
        (FirConstant::UInt(value), Ty::UShort) => FirConstant::UInt(i64::from(
            (*value as u16).wrapping_add_signed(i16::from(delta)),
        )),
        (FirConstant::UInt(value), Ty::UInt) => FirConstant::UInt(i64::from(
            (*value as u32).wrapping_add_signed(i32::from(delta)),
        )),
        (FirConstant::ULong(value), Ty::ULong) => {
            FirConstant::ULong(value.wrapping_add(i64::from(delta)))
        }
        (FirConstant::Float(value), Ty::Float) => FirConstant::Float(value + f32::from(delta)),
        (FirConstant::Double(value), Ty::Double) => FirConstant::Double(value + f64::from(delta)),
        _ => return None,
    })
}

/// Convert a value through an annotated numeric declaration. Unsigned sources retain their
/// magnitude, integral results wrap at the target width, and floating inputs to unsigned
/// integers truncate and saturate (NaN becomes zero).
pub(crate) fn convert_intrinsic_numeric(
    value: &FirConstant,
    source: Ty,
    target: Ty,
) -> Option<FirConstant> {
    let source = source.non_null().canonical_semantic();
    let target = target.non_null().canonical_semantic();
    let integer = match (value, source) {
        (FirConstant::Float(value), Ty::Float) => floating_to_unsigned(f64::from(*value), target)?,
        (FirConstant::Double(value), Ty::Double) => floating_to_unsigned(*value, target)?,
        (FirConstant::Int(value), Ty::Byte | Ty::Short | Ty::Int)
        | (FirConstant::Long(value), Ty::Long) => i128::from(*value),
        _ => i128::from(unsigned_constant(value, source)?),
    };
    Some(match target {
        Ty::Float => FirConstant::Float(integer as f64 as f32),
        Ty::Double => FirConstant::Double(integer as f64),
        _ => wrap_integral_constant(integer, target)?,
    })
}

fn floating_to_unsigned(value: f64, target: Ty) -> Option<i128> {
    match target {
        Ty::UInt => Some(i128::from(value as u32)),
        Ty::ULong => Some(i128::from(value as u64)),
        _ => None,
    }
}

/// Wrap a signed or unsigned integer to the declared type's checked FIR representation.
pub(crate) fn wrap_integral_constant(value: i128, ty: Ty) -> Option<FirConstant> {
    Some(match ty {
        Ty::Byte => FirConstant::Int(i64::from(value as i8)),
        Ty::Short => FirConstant::Int(i64::from(value as i16)),
        Ty::Int => FirConstant::Int(i64::from(value as i32)),
        Ty::Long => FirConstant::Long(value as i64),
        Ty::UByte => FirConstant::UInt(i64::from(value as u8)),
        Ty::UShort => FirConstant::UInt(i64::from(value as u16)),
        Ty::UInt => FirConstant::UInt(i64::from(value as u32)),
        Ty::ULong => FirConstant::ULong(value as u64 as i64),
        _ => return None,
    })
}

/// The magnitude of an unsigned constant of type `ty`, read at that type's width.
pub fn unsigned_constant(value: &FirConstant, ty: Ty) -> Option<u64> {
    Some(match (value, ty.non_null().canonical_semantic()) {
        (FirConstant::UInt(value), Ty::UByte) => u64::from(*value as u8),
        (FirConstant::UInt(value), Ty::UShort) => u64::from(*value as u16),
        (FirConstant::UInt(value), Ty::UInt) => u64::from(*value as u32),
        (FirConstant::ULong(value), Ty::ULong) => *value as u64,
        _ => return None,
    })
}

/// Append the `toString()` text of a constant of type `ty`, as a template or `toString()` does.
pub fn push_constant_text(value: &FirConstant, ty: Ty, text: &mut KtStringBuf) -> Option<()> {
    match value {
        FirConstant::String(value) => text.push_kt(value),
        FirConstant::Null => text.push_str("null"),
        FirConstant::Boolean(value) => text.push_str(if *value { "true" } else { "false" }),
        FirConstant::Char(value) => text.push_unit(*value),
        FirConstant::Int(value) | FirConstant::Long(value) => text.push_str(&value.to_string()),
        FirConstant::UInt(_) | FirConstant::ULong(_) => {
            text.push_str(&unsigned_constant(value, ty)?.to_string())
        }
        FirConstant::Float(value) => crate::kt_string::push_f32(*value, text)?,
        FirConstant::Double(value) => crate::kt_string::push_f64(*value, text)?,
    }
    Some(())
}

/// `String.length` of a constant string: its UTF-16 length.
pub fn constant_string_length(value: &FirConstant) -> Option<i64> {
    let FirConstant::String(text) = value else {
        return None;
    };
    i64::try_from(text.len_utf16()).ok()
}

/// `Comparable.compareTo` of two builtin scalar constants, as the JVM and kotlinc's evaluator
/// compute it. A floating pair is ordered totally (`-0.0` below `0.0`, every NaN above positive
/// infinity and equal to itself), unlike the relational operators; `false` is below `true`; a
/// mixed pair is compared in the wider floating type of the declaration (`Int.compareTo(Float)`
/// converts the `Int` to a `Float`, so `16777217.compareTo(16777216f)` is zero).
pub(crate) fn scalar_compare_to(
    lhs: &FirConstant,
    lhs_ty: Ty,
    rhs: &FirConstant,
    rhs_ty: Ty,
) -> Option<std::cmp::Ordering> {
    enum Scalar {
        Integral(i64),
        Float(f32),
        Double(f64),
    }
    fn read(value: &FirConstant, ty: Ty) -> Option<Scalar> {
        Some(match (value, ty.non_null().canonical_semantic()) {
            (FirConstant::Int(value), Ty::Byte | Ty::Short | Ty::Int) => Scalar::Integral(*value),
            (FirConstant::Long(value), Ty::Long) => Scalar::Integral(*value),
            (FirConstant::Char(value), Ty::Char) => Scalar::Integral(i64::from(*value)),
            (FirConstant::Float(value), Ty::Float) => Scalar::Float(*value),
            (FirConstant::Double(value), Ty::Double) => Scalar::Double(*value),
            _ => return None,
        })
    }
    fn as_f64(scalar: &Scalar) -> f64 {
        match scalar {
            Scalar::Integral(value) => *value as f64,
            Scalar::Float(value) => f64::from(*value),
            Scalar::Double(value) => *value,
        }
    }
    fn as_f32(scalar: &Scalar) -> f32 {
        match scalar {
            Scalar::Integral(value) => *value as f32,
            Scalar::Float(value) => *value,
            Scalar::Double(value) => *value as f32,
        }
    }
    fn total(lhs: f64, rhs: f64) -> std::cmp::Ordering {
        match (lhs.is_nan(), rhs.is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => lhs.total_cmp(&rhs),
        }
    }
    if let (FirConstant::Boolean(lhs), FirConstant::Boolean(rhs)) = (lhs, rhs) {
        return Some(lhs.cmp(rhs));
    }
    if (lhs_ty.non_null().canonical_semantic() == Ty::Char)
        != (rhs_ty.non_null().canonical_semantic() == Ty::Char)
    {
        return None;
    }
    let (lhs, rhs) = (read(lhs, lhs_ty)?, read(rhs, rhs_ty)?);
    Some(match (&lhs, &rhs) {
        (Scalar::Integral(lhs), Scalar::Integral(rhs)) => lhs.cmp(rhs),
        (Scalar::Double(_), _) | (_, Scalar::Double(_)) => total(as_f64(&lhs), as_f64(&rhs)),
        _ => total(f64::from(as_f32(&lhs)), f64::from(as_f32(&rhs))),
    })
}

/// Evaluate a builtin [`ConstNumericOperation`] on two constant operands, wrapped to `result`.
/// A division by zero returns `None`.
pub(crate) fn evaluate_const_numeric(
    operation: ConstNumericOperation,
    receiver: (&FirConstant, Ty),
    other: (&FirConstant, Ty),
    result: Ty,
) -> Option<FirConstant> {
    let (lhs, lhs_ty) = receiver;
    let (rhs, rhs_ty) = other;
    match operation {
        ConstNumericOperation::CompareTo => Some(FirConstant::Int(
            unsigned_constant(lhs, lhs_ty)?.cmp(&unsigned_constant(rhs, rhs_ty)?) as i64,
        )),
        _ if matches!(lhs_ty.non_null(), Ty::Float | Ty::Double) => {
            floating_modulo(operation, (lhs, lhs_ty), (rhs, rhs_ty), result)
        }
        _ => {
            let lhs = integral(lhs, lhs_ty)?;
            let rhs = integral(rhs, rhs_ty)?;
            let value = wrapping_integral(operation, lhs, rhs)?;
            wrap_integral_constant(value, result)
        }
    }
}

fn wrapping_integral(operation: ConstNumericOperation, lhs: i128, rhs: i128) -> Option<i128> {
    if rhs == 0
        && matches!(
            operation,
            ConstNumericOperation::Divide
                | ConstNumericOperation::Remainder
                | ConstNumericOperation::FloorDivide
                | ConstNumericOperation::Modulo
        )
    {
        return None;
    }
    Some(match operation {
        ConstNumericOperation::Add => lhs.wrapping_add(rhs),
        ConstNumericOperation::Subtract => lhs.wrapping_sub(rhs),
        ConstNumericOperation::Multiply => lhs.wrapping_mul(rhs),
        ConstNumericOperation::Divide => lhs.wrapping_div(rhs),
        ConstNumericOperation::Remainder => lhs.wrapping_rem(rhs),
        ConstNumericOperation::FloorDivide => {
            let quotient = lhs.wrapping_div(rhs);
            if lhs.wrapping_rem(rhs) != 0 && (lhs < 0) != (rhs < 0) {
                quotient.wrapping_sub(1)
            } else {
                quotient
            }
        }
        ConstNumericOperation::Modulo => {
            let remainder = lhs.wrapping_rem(rhs);
            if remainder != 0 && ((remainder < 0) != (rhs < 0)) {
                remainder.wrapping_add(rhs)
            } else {
                remainder
            }
        }
        ConstNumericOperation::BitwiseAnd => lhs & rhs,
        ConstNumericOperation::BitwiseOr => lhs | rhs,
        ConstNumericOperation::BitwiseXor => lhs ^ rhs,
        ConstNumericOperation::CompareTo | ConstNumericOperation::BitwiseNot => return None,
    })
}

/// Evaluate a unary [`ConstNumericOperation`] (`inv`) on one constant operand, wrapped to `result`.
pub(crate) fn evaluate_const_numeric_unary(
    operation: ConstNumericOperation,
    receiver: (&FirConstant, Ty),
    result: Ty,
) -> Option<FirConstant> {
    match operation {
        ConstNumericOperation::BitwiseNot => {
            let value = integral(receiver.0, receiver.1)?;
            wrap_integral_constant(!value, result)
        }
        _ => None,
    }
}

/// `Any.equals` on a builtin constant value: boxed equality semantics. Values of different types
/// are unequal (`1.equals(1L)`), floating values compare canonical bits (`NaN` equals itself, `0.0`
/// does not equal `-0.0`), unsigned values compare at their declared width, and no value equals `null`.
pub(crate) fn constant_value_equals(
    receiver: (&FirConstant, Ty),
    other: (&FirConstant, Ty),
) -> bool {
    let receiver_ty = receiver.1.non_null().canonical_semantic();
    let other_ty = other.1.non_null().canonical_semantic();
    if matches!(other.0, FirConstant::Null) || receiver_ty != other_ty {
        return false;
    }
    if receiver_ty.is_unsigned() {
        return unsigned_constant(receiver.0, receiver_ty) == unsigned_constant(other.0, other_ty);
    }
    match (receiver.0, other.0) {
        (FirConstant::Float(lhs), FirConstant::Float(rhs)) => {
            canonical_f32_bits(*lhs) == canonical_f32_bits(*rhs)
        }
        (FirConstant::Double(lhs), FirConstant::Double(rhs)) => {
            canonical_f64_bits(*lhs) == canonical_f64_bits(*rhs)
        }
        (lhs, rhs) => lhs == rhs,
    }
}

/// Java's `Float.floatToIntBits`: every NaN is one value.
fn canonical_f32_bits(value: f32) -> u32 {
    if value.is_nan() {
        f32::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

/// Java's `Double.doubleToLongBits`: every NaN is one value.
fn canonical_f64_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

fn floating_modulo(
    operation: ConstNumericOperation,
    receiver: (&FirConstant, Ty),
    other: (&FirConstant, Ty),
    result: Ty,
) -> Option<FirConstant> {
    if operation != ConstNumericOperation::Modulo {
        return None;
    }
    let (lhs, rhs) = (
        floating(receiver.0, receiver.1)?,
        floating(other.0, other.1)?,
    );
    Some(match result {
        Ty::Float => {
            let (lhs, rhs) = (lhs as f32, rhs as f32);
            let remainder = lhs % rhs;
            FirConstant::Float(if remainder != 0.0 && remainder.signum() != rhs.signum() {
                remainder + rhs
            } else {
                remainder
            })
        }
        Ty::Double => {
            let remainder = lhs % rhs;
            FirConstant::Double(if remainder != 0.0 && remainder.signum() != rhs.signum() {
                remainder + rhs
            } else {
                remainder
            })
        }
        _ => return None,
    })
}

fn integral(value: &FirConstant, ty: Ty) -> Option<i128> {
    match (value, ty.non_null().canonical_semantic()) {
        (FirConstant::Int(value), Ty::Byte | Ty::Short | Ty::Int) => Some(i128::from(*value)),
        (FirConstant::Long(value), Ty::Long) => Some(i128::from(*value)),
        _ => unsigned_constant(value, ty).map(i128::from),
    }
}

fn floating(value: &FirConstant, ty: Ty) -> Option<f64> {
    match (value, ty.non_null().canonical_semantic()) {
        (FirConstant::Float(value), Ty::Float) => Some(f64::from(*value)),
        (FirConstant::Double(value), Ty::Double) => Some(*value),
        _ => None,
    }
}

/// `String.compareTo` is Java's: the first differing UTF-16 unit's difference, else the length
/// difference.
pub(crate) fn string_compare_to(lhs: &KtString, rhs: &KtString) -> Option<i64> {
    match lhs.units().zip(rhs.units()).find(|(lhs, rhs)| lhs != rhs) {
        Some((lhs, rhs)) => Some(i64::from(lhs) - i64::from(rhs)),
        None => Some(i64::try_from(lhs.len_utf16()).ok()? - i64::try_from(rhs.len_utf16()).ok()?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn scalar_compare_to_handles_mixed_widths_zeroes_nan_and_char() {
        let double = |v| FirConstant::Double(v);
        let float = |v| FirConstant::Float(v);
        let int = |v| FirConstant::Int(v);
        let long = |v| FirConstant::Long(v);
        let char_ = |v| FirConstant::Char(v);

        assert_eq!(
            scalar_compare_to(&double(2.0), Ty::Double, &int(2), Ty::Byte),
            Some(Ordering::Equal)
        );
        assert_eq!(
            scalar_compare_to(&float(1.5), Ty::Float, &int(2), Ty::Short),
            Some(Ordering::Less)
        );
        assert_eq!(
            scalar_compare_to(&long(3), Ty::Long, &int(2), Ty::Int),
            Some(Ordering::Greater)
        );
        assert_eq!(
            scalar_compare_to(&double(-0.0), Ty::Double, &double(0.0), Ty::Double),
            Some(Ordering::Less)
        );
        assert_eq!(
            scalar_compare_to(&double(f64::NAN), Ty::Double, &double(1.0), Ty::Double),
            Some(Ordering::Greater)
        );
        assert_eq!(
            scalar_compare_to(&char_(b'a' as u16), Ty::Char, &char_(b'b' as u16), Ty::Char),
            Some(Ordering::Less)
        );
        assert_eq!(
            scalar_compare_to(&char_(b'a' as u16), Ty::Char, &int(97), Ty::Int),
            None
        );
    }

    #[test]
    fn evaluate_const_numeric_handles_signed_floor_div_and_mod() {
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::FloorDivide,
                (&FirConstant::Int(-1), Ty::Byte),
                (&FirConstant::Int(2), Ty::Byte),
                Ty::Int,
            ),
            Some(FirConstant::Int(-1))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::Modulo,
                (&FirConstant::Int(-3), Ty::Short),
                (&FirConstant::Int(2), Ty::Short),
                Ty::Short,
            ),
            Some(FirConstant::Int(1))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::Modulo,
                (&FirConstant::Long(-1), Ty::Long),
                (&FirConstant::Long(2), Ty::Long),
                Ty::Long,
            ),
            Some(FirConstant::Long(1))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::Modulo,
                (&FirConstant::Float(-1.0), Ty::Float),
                (&FirConstant::Float(2.0), Ty::Float),
                Ty::Float,
            ),
            Some(FirConstant::Float(1.0))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::Modulo,
                (&FirConstant::Double(-1.0), Ty::Double),
                (&FirConstant::Double(2.0), Ty::Double),
                Ty::Double,
            ),
            Some(FirConstant::Double(1.0))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::FloorDivide,
                (&FirConstant::Int(1), Ty::Int),
                (&FirConstant::Int(0), Ty::Int),
                Ty::Int,
            ),
            None
        );
    }

    #[test]
    fn fir_constant_to_library_const_round_trips_scalar_and_string_types() {
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Boolean(true), Ty::Boolean),
            Some(LibraryConst {
                ty: Ty::Boolean,
                value: LibConst::Int(1),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Char(b'Z' as u16), Ty::Char),
            Some(LibraryConst {
                ty: Ty::Char,
                value: LibConst::Int(90),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Int(-2), Ty::Byte),
            Some(LibraryConst {
                ty: Ty::Byte,
                value: LibConst::Int(-2),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::UInt(250), Ty::UByte),
            Some(LibraryConst {
                ty: Ty::UByte,
                value: LibConst::Int(250),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::ULong(-1), Ty::ULong),
            Some(LibraryConst {
                ty: Ty::ULong,
                value: LibConst::Long(-1),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Float(1.25), Ty::Float),
            Some(LibraryConst {
                ty: Ty::Float,
                value: LibConst::Float(1.25),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Double(2.5), Ty::Double),
            Some(LibraryConst {
                ty: Ty::Double,
                value: LibConst::Double(2.5),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::String(KtString::from("ok")), Ty::String),
            Some(LibraryConst {
                ty: Ty::String,
                value: LibConst::Str(KtString::from("ok")),
            })
        );
        assert_eq!(
            fir_constant_to_library_const(FirConstant::Int(1), Ty::Long),
            None
        );
    }

    #[test]
    fn subword_bitwise_and_constant_value_equals_match_kotlin_semantics() {
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::BitwiseAnd,
                (&FirConstant::Int(-1), Ty::Byte),
                (&FirConstant::Int(0x0f), Ty::Byte),
                Ty::Byte,
            ),
            Some(FirConstant::Int(0x0f))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::BitwiseOr,
                (&FirConstant::Int(1), Ty::Short),
                (&FirConstant::Int(-128), Ty::Short),
                Ty::Short,
            ),
            Some(FirConstant::Int(-127))
        );
        assert_eq!(
            evaluate_const_numeric(
                ConstNumericOperation::BitwiseXor,
                (&FirConstant::UInt(12), Ty::UByte),
                (&FirConstant::UInt(10), Ty::UByte),
                Ty::UByte,
            ),
            Some(FirConstant::UInt(6))
        );
        assert_eq!(
            evaluate_const_numeric_unary(
                ConstNumericOperation::BitwiseNot,
                (&FirConstant::UInt(0), Ty::UByte),
                Ty::UByte,
            ),
            Some(FirConstant::UInt(255))
        );
        assert_eq!(
            evaluate_const_numeric_unary(
                ConstNumericOperation::BitwiseNot,
                (&FirConstant::Int(1), Ty::Short),
                Ty::Short,
            ),
            Some(FirConstant::Int(-2))
        );

        assert!(constant_value_equals(
            (&FirConstant::Int(1), Ty::Int),
            (&FirConstant::Int(1), Ty::Int)
        ));
        assert!(!constant_value_equals(
            (&FirConstant::Int(1), Ty::Int),
            (&FirConstant::Long(1), Ty::Long)
        ));
        assert!(!constant_value_equals(
            (&FirConstant::Int(1), Ty::Int),
            (&FirConstant::Null, Ty::Null)
        ));
        assert!(constant_value_equals(
            (&FirConstant::Double(f64::NAN), Ty::Double),
            (
                &FirConstant::Double(f64::from_bits(0x7ff8_0000_0000_0001)),
                Ty::Double
            )
        ));
        assert!(!constant_value_equals(
            (&FirConstant::Double(0.0), Ty::Double),
            (&FirConstant::Double(-0.0), Ty::Double)
        ));
        assert!(constant_value_equals(
            (&FirConstant::UInt(255), Ty::UByte),
            (&FirConstant::UInt(-1), Ty::UByte)
        ));
    }
}
