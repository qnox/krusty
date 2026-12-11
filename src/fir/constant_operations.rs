//! The builtin operations kotlinc's constant evaluator applies to constant values. Both the
//! constant-context evaluator (annotation arguments and `const val` initializers) and body folding
//! evaluate them here, so each operation has one definition; each caller keeps only its own rule
//! for when an operation is eligible.

use crate::kt_string::{KtString, KtStringBuf};
use crate::libraries::{LibConst, LibraryConst};
use crate::types::Ty;

use super::FirConstant;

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
        Some(match (value, ty.non_null()) {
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
    let (lhs, rhs) = (read(lhs, lhs_ty)?, read(rhs, rhs_ty)?);
    Some(match (&lhs, &rhs) {
        (Scalar::Integral(lhs), Scalar::Integral(rhs)) => lhs.cmp(rhs),
        (Scalar::Double(_), _) | (_, Scalar::Double(_)) => total(as_f64(&lhs), as_f64(&rhs)),
        _ => total(f64::from(as_f32(&lhs)), f64::from(as_f32(&rhs))),
    })
}

/// `String.compareTo` is Java's: the first differing UTF-16 unit's difference, else the length
/// difference.
pub(crate) fn string_compare_to(lhs: &KtString, rhs: &KtString) -> Option<i64> {
    match lhs.units().zip(rhs.units()).find(|(lhs, rhs)| lhs != rhs) {
        Some((lhs, rhs)) => Some(i64::from(lhs) - i64::from(rhs)),
        None => Some(i64::try_from(lhs.len_utf16()).ok()? - i64::try_from(rhs.len_utf16()).ok()?),
    }
}
