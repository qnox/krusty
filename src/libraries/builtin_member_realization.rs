//! Provider-boundary realization of normalized Kotlin builtin members.
//!
//! `.kotlin_builtins` supplies the declaration identity, full source signature, and modifiers.
//! This module maps only an exact declaration to the compiler operation it denotes. The selected
//! backend decides how to implement that operation. A coincidental member spelling is never enough:
//! every operation below checks its semantic owner, complete parameter list, result, and the
//! modifier that makes the spelling an operator or infix declaration where Kotlin requires one.

use crate::libraries::{
    builtin_declaration::BuiltinMemberDeclaration, CompilerIntrinsic, MemberRealization,
    PrimitiveBinaryIntrinsic, PrimitiveUnaryIntrinsic,
};
use crate::types::{Ty, TypeName};

impl MemberRealization {
    /// The compiler operation carried by this exact provider realization, if any.
    ///
    /// Classifier declarations use `MemberRealization` while normalized callable candidates use
    /// `LibraryCallable::compiler_intrinsic`. Keeping the projection here makes either direction of
    /// that provider-boundary conversion preserve the same typed declaration fact.
    pub const fn compiler_intrinsic(self) -> Option<CompilerIntrinsic> {
        match self {
            Self::Intrinsic(intrinsic) => Some(intrinsic),
            Self::Dispatch | Self::Direct { .. } | Self::RangeConstruction { .. } => None,
        }
    }

    /// The source range operator this exact provider realization constructs, if any.
    pub const fn range_construction(self) -> Option<crate::fir::FirRangeOperation> {
        match self {
            Self::RangeConstruction { open_end: false } => {
                Some(crate::fir::FirRangeOperation::Through)
            }
            Self::RangeConstruction { open_end: true } => {
                Some(crate::fir::FirRangeOperation::OpenEnd)
            }
            Self::Dispatch | Self::Direct { .. } | Self::Intrinsic(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scalar {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    Char,
    Boolean,
}

impl Scalar {
    fn ty(self) -> Ty {
        match self {
            Self::Byte => Ty::Byte,
            Self::Short => Ty::Short,
            Self::Int => Ty::Int,
            Self::Long => Ty::Long,
            Self::Float => Ty::Float,
            Self::Double => Ty::Double,
            Self::Char => Ty::Char,
            Self::Boolean => Ty::Boolean,
        }
    }

    fn numeric_rank(self) -> Option<u8> {
        match self {
            Self::Byte | Self::Short | Self::Int => Some(0),
            Self::Long => Some(1),
            Self::Float => Some(2),
            Self::Double => Some(3),
            Self::Char | Self::Boolean => None,
        }
    }
}

fn owner_scalar(owner: TypeName) -> Option<Scalar> {
    if owner.matches("kotlin/Byte") {
        Some(Scalar::Byte)
    } else if owner.matches("kotlin/Short") {
        Some(Scalar::Short)
    } else if owner.matches("kotlin/Int") {
        Some(Scalar::Int)
    } else if owner.matches("kotlin/Long") {
        Some(Scalar::Long)
    } else if owner.matches("kotlin/Float") {
        Some(Scalar::Float)
    } else if owner.matches("kotlin/Double") {
        Some(Scalar::Double)
    } else if owner.matches("kotlin/Char") {
        Some(Scalar::Char)
    } else if owner.matches("kotlin/Boolean") {
        Some(Scalar::Boolean)
    } else {
        None
    }
}

/// Scalar types in a decoded builtin signature are already canonical `Ty` variants. Deliberately
/// reject nullable and object-shaped approximations instead of accepting a second representation.
fn signature_scalar(ty: Ty) -> Option<Scalar> {
    match ty {
        Ty::Byte => Some(Scalar::Byte),
        Ty::Short => Some(Scalar::Short),
        Ty::Int => Some(Scalar::Int),
        Ty::Long => Some(Scalar::Long),
        Ty::Float => Some(Scalar::Float),
        Ty::Double => Some(Scalar::Double),
        Ty::Char => Some(Scalar::Char),
        Ty::Boolean => Some(Scalar::Boolean),
        _ => None,
    }
}

fn promoted_numeric(left: Scalar, right: Scalar) -> Option<Ty> {
    let rank = left.numeric_rank()?.max(right.numeric_rank()?);
    Some(match rank {
        0 => Ty::Int,
        1 => Ty::Long,
        2 => Ty::Float,
        3 => Ty::Double,
        _ => return None,
    })
}

fn unary_result(receiver: Scalar) -> Option<Ty> {
    Some(match receiver {
        Scalar::Byte | Scalar::Short | Scalar::Int => Ty::Int,
        Scalar::Long => Ty::Long,
        Scalar::Float => Ty::Float,
        Scalar::Double => Ty::Double,
        Scalar::Char | Scalar::Boolean => return None,
    })
}

fn conversion_result(name: &str) -> Option<Ty> {
    Some(match name {
        "toByte" => Ty::Byte,
        "toShort" => Ty::Short,
        "toInt" => Ty::Int,
        "toLong" => Ty::Long,
        "toFloat" => Ty::Float,
        "toDouble" => Ty::Double,
        "toChar" => Ty::Char,
        _ => return None,
    })
}

/// An unsigned value class' conversion to its signed physical carrier. The normalized provider
/// declaration owns this fact: the exact builtin classifier, empty parameter list and signed
/// result all participate, so an equal source spelling on another class remains ordinary.
fn unsigned_carrier_conversion(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    if !facts.params.is_empty() {
        return false;
    }
    match (facts.owner, facts.name, facts.ret) {
        (owner, "toByte", Ty::Byte) => owner == crate::types::wk::ubyte(),
        (owner, "toShort", Ty::Short) => owner == crate::types::wk::ushort(),
        (owner, "toInt", Ty::Int) => owner == crate::types::wk::uint(),
        (owner, "toLong", Ty::Long) => owner == crate::types::wk::ulong(),
        _ => false,
    }
}

fn primitive_binary(facts: &BuiltinMemberDeclaration<'_>) -> Option<CompilerIntrinsic> {
    let operation = primitive_binary_operation(facts)?;
    let zero_divisor = super::ZeroDivisorCheck::for_primitive(operation, facts.ret);
    Some(CompilerIntrinsic::PrimitiveBinary(operation, zero_divisor))
}

/// The arithmetic operation a builtin scalar `plus`, `minus`, `times`, `div` or `rem` operator
/// declaration is, from its exact owner, parameter and result. This is the one definition both the
/// provider's realization and the checker's constant evaluation read.
fn primitive_binary_operation(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<PrimitiveBinaryIntrinsic> {
    if !facts.is_operator || facts.params.len() != 1 {
        return None;
    }
    let left = owner_scalar(facts.owner)?;
    let right = signature_scalar(facts.params[0])?;
    let expected = match (facts.name, left, right) {
        ("plus", Scalar::Char, Scalar::Int) => Ty::Char,
        ("minus", Scalar::Char, Scalar::Int) => Ty::Char,
        ("minus", Scalar::Char, Scalar::Char) => Ty::Int,
        ("plus" | "minus" | "times" | "div" | "rem", left, right) => promoted_numeric(left, right)?,
        _ => return None,
    };
    if facts.ret != expected {
        return None;
    }
    Some(match facts.name {
        "plus" => PrimitiveBinaryIntrinsic::Add,
        "minus" => PrimitiveBinaryIntrinsic::Subtract,
        "times" => PrimitiveBinaryIntrinsic::Multiply,
        "div" => PrimitiveBinaryIntrinsic::Divide,
        "rem" => PrimitiveBinaryIntrinsic::Remainder,
        _ => return None,
    })
}

/// The operation a builtin scalar `unaryPlus` or `unaryMinus` operator declaration is.
fn primitive_unary_operation(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<PrimitiveUnaryIntrinsic> {
    (matches!(facts.name, "unaryPlus" | "unaryMinus")
        && facts.is_operator
        && facts.params.is_empty()
        && owner_scalar(facts.owner).and_then(unary_result) == Some(facts.ret))
    .then(|| {
        if facts.name == "unaryPlus" {
            PrimitiveUnaryIntrinsic::Identity
        } else {
            PrimitiveUnaryIntrinsic::Negate
        }
    })
}

/// Whether the declaration is `Boolean.not()`.
pub(crate) fn is_boolean_not(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    facts.owner.matches("kotlin/Boolean")
        && facts.name == "not"
        && facts.is_operator
        && facts.params.is_empty()
        && facts.ret == Ty::Boolean
}

/// A builtin scalar member the checker's constant evaluation folds when it is called explicitly,
/// read from its complete declaration. The provider's realization classifies the same members
/// with the same matches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScalarMemberOperation {
    Binary(PrimitiveBinaryIntrinsic),
    Compare,
    StringCompare,
    Unary(PrimitiveUnaryIntrinsic),
    BooleanNot,
}

pub(crate) fn scalar_member_operation(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<ScalarMemberOperation> {
    if let Some(operation) = primitive_binary_operation(facts) {
        return Some(ScalarMemberOperation::Binary(operation));
    }
    if is_primitive_compare(facts) {
        return Some(ScalarMemberOperation::Compare);
    }
    if is_string_compare(facts) {
        return Some(ScalarMemberOperation::StringCompare);
    }
    if let Some(operation) = primitive_unary_operation(facts) {
        return Some(ScalarMemberOperation::Unary(operation));
    }
    is_boolean_not(facts).then_some(ScalarMemberOperation::BooleanNot)
}

fn primitive_compare(facts: &BuiltinMemberDeclaration<'_>) -> Option<CompilerIntrinsic> {
    is_primitive_compare(facts).then_some(CompilerIntrinsic::PrimitiveCompare)
}

/// Whether the declaration is a builtin scalar `compareTo` operator over two numeric, two `Char`
/// or two `Boolean` values.
pub(crate) fn is_primitive_compare(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    if facts.name != "compareTo"
        || !facts.is_operator
        || facts.params.len() != 1
        || facts.ret != Ty::Int
    {
        return false;
    }
    let (Some(left), Some(right)) = (owner_scalar(facts.owner), signature_scalar(facts.params[0]))
    else {
        return false;
    };
    match (left, right) {
        (Scalar::Char, Scalar::Char) | (Scalar::Boolean, Scalar::Boolean) => true,
        (left, right) => left.numeric_rank().is_some() && right.numeric_rank().is_some(),
    }
}

/// Exact operand and lowering facts for a builtin primitive binary operator (`plus`, `minus`,
/// `times`, `div`, `rem`, bitwise binary, or shift).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PrimitiveBinarySignature {
    pub(crate) operation: crate::fir::FirBinaryOperation,
    pub(crate) zero_divisor: Option<super::ZeroDivisorCheck>,
    pub(crate) lhs_target: Ty,
    pub(crate) rhs_target: Ty,
}

/// Exact signature recognition for builtin primitive binary operators and bitwise/shift infixes.
pub(crate) fn primitive_binary_signature(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<PrimitiveBinarySignature> {
    if let Some(intrinsic) = primitive_binary_operation(facts) {
        let operation = match intrinsic {
            PrimitiveBinaryIntrinsic::Add => crate::fir::FirBinaryOperation::Add,
            PrimitiveBinaryIntrinsic::Subtract => crate::fir::FirBinaryOperation::Subtract,
            PrimitiveBinaryIntrinsic::Multiply => crate::fir::FirBinaryOperation::Multiply,
            PrimitiveBinaryIntrinsic::Divide => crate::fir::FirBinaryOperation::Divide,
            PrimitiveBinaryIntrinsic::Remainder => crate::fir::FirBinaryOperation::Remainder,
        };
        let zero_divisor = super::ZeroDivisorCheck::for_primitive(intrinsic, facts.ret);
        let (lhs_target, rhs_target) =
            if owner_scalar(facts.owner) == Some(Scalar::Char) && facts.ret == Ty::Char {
                (Ty::Char, Ty::Int)
            } else {
                let target = facts.ret.canonical_semantic().non_null();
                (target, target)
            };
        return Some(PrimitiveBinarySignature {
            operation,
            zero_divisor,
            lhs_target,
            rhs_target,
        });
    }
    let (operation, lhs_target, rhs_target) = bitwise_binary_call(facts)?;
    Some(PrimitiveBinarySignature {
        operation,
        zero_divisor: None,
        lhs_target,
        rhs_target,
    })
}

/// Exact signature recognition for builtin scalar unary operators (`unaryPlus`, `unaryMinus`,
/// and `inv`).
pub(crate) fn primitive_unary_call(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<crate::fir::FirUnaryOperation> {
    if let Some(unary) = primitive_unary_operation(facts) {
        return Some(match unary {
            PrimitiveUnaryIntrinsic::Identity => crate::fir::FirUnaryOperation::Identity,
            PrimitiveUnaryIntrinsic::Negate => crate::fir::FirUnaryOperation::Negate,
        });
    }
    is_primitive_bit_not(facts).then_some(crate::fir::FirUnaryOperation::BitwiseNot)
}

/// Whether `facts` is the exact `kotlin.String.plus(Any?): String` member declaration.
pub(crate) fn is_string_plus_member_declaration(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    facts.owner.matches("kotlin/String")
        && facts.name == "plus"
        && facts.is_operator
        && facts.params == [Ty::nullable(Ty::obj("kotlin/Any"))]
        && facts.ret == Ty::String
}

fn is_primitive_bit_not(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    let Some(receiver) = owner_scalar(facts.owner) else {
        return false;
    };
    facts.name == "inv"
        && matches!(receiver, Scalar::Int | Scalar::Long)
        && facts.params.is_empty()
        && facts.ret == receiver.ty()
}

fn bitwise_binary_call(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<(crate::fir::FirBinaryOperation, Ty, Ty)> {
    let receiver = owner_scalar(facts.owner)?;
    let receiver_ty = receiver.ty();
    match facts.name {
        "and" | "or" | "xor"
            if facts.is_infix
                && matches!(receiver, Scalar::Int | Scalar::Long | Scalar::Boolean)
                && facts.params == [receiver_ty]
                && facts.ret == receiver_ty =>
        {
            let operation = match facts.name {
                "and" => crate::fir::FirBinaryOperation::BitwiseAnd,
                "or" => crate::fir::FirBinaryOperation::BitwiseOr,
                "xor" => crate::fir::FirBinaryOperation::BitwiseXor,
                _ => return None,
            };
            Some((operation, receiver_ty, receiver_ty))
        }
        "shl" | "shr" | "ushr"
            if facts.is_infix
                && matches!(receiver, Scalar::Int | Scalar::Long)
                && facts.params == [Ty::Int]
                && facts.ret == receiver_ty =>
        {
            let operation = match facts.name {
                "shl" => crate::fir::FirBinaryOperation::ShiftLeft,
                "shr" => crate::fir::FirBinaryOperation::ShiftRight,
                "ushr" => crate::fir::FirBinaryOperation::UnsignedShiftRight,
                _ => return None,
            };
            Some((operation, receiver_ty, Ty::Int))
        }
        _ => None,
    }
}

fn primitive_bit_operation(facts: &BuiltinMemberDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if is_primitive_bit_not(facts) {
        return Some(CompilerIntrinsic::PrimitiveBitNot);
    }
    let (operation, _, _) = bitwise_binary_call(facts)?;
    Some(match operation {
        crate::fir::FirBinaryOperation::BitwiseAnd => CompilerIntrinsic::PrimitiveBitAnd,
        crate::fir::FirBinaryOperation::BitwiseOr => CompilerIntrinsic::PrimitiveBitOr,
        crate::fir::FirBinaryOperation::BitwiseXor => CompilerIntrinsic::PrimitiveBitXor,
        crate::fir::FirBinaryOperation::ShiftLeft => CompilerIntrinsic::PrimitiveShiftLeft,
        crate::fir::FirBinaryOperation::ShiftRight => CompilerIntrinsic::PrimitiveShiftRight,
        crate::fir::FirBinaryOperation::UnsignedShiftRight => {
            CompilerIntrinsic::PrimitiveUnsignedShiftRight
        }
        _ => return None,
    })
}

fn range_result(left: Scalar, right: Scalar) -> Option<Ty> {
    match (left, right) {
        (Scalar::Char, Scalar::Char) => Some(Ty::obj("kotlin/ranges/CharRange")),
        (left, right)
            if matches!(left, Scalar::Byte | Scalar::Short | Scalar::Int)
                && matches!(right, Scalar::Byte | Scalar::Short | Scalar::Int) =>
        {
            Some(Ty::obj("kotlin/ranges/IntRange"))
        }
        (left, right)
            if matches!(
                left,
                Scalar::Byte | Scalar::Short | Scalar::Int | Scalar::Long
            ) && matches!(
                right,
                Scalar::Byte | Scalar::Short | Scalar::Int | Scalar::Long
            ) =>
        {
            Some(Ty::obj("kotlin/ranges/LongRange"))
        }
        _ => None,
    }
}

/// `UByte`/`UShort`/`UInt`/`ULong` `rangeTo`/`rangeUntil`, which kotlinc constructs as directly
/// as the builtin range operators (`UByte` and `UShort` widen to `UIntRange`). Their declarations
/// come from the unsigned value classes' Kotlin metadata rather than `.kotlin_builtins`.
pub(crate) fn unsigned_range_construction(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<MemberRealization> {
    use crate::types::wk;
    let open_end = match facts.name {
        "rangeTo" => false,
        "rangeUntil" => true,
        _ => return None,
    };
    let (element, range) = if facts.owner == wk::ubyte() {
        (Ty::UByte, wk::uint_range())
    } else if facts.owner == wk::ushort() {
        (Ty::UShort, wk::uint_range())
    } else if facts.owner == wk::uint() {
        (Ty::UInt, wk::uint_range())
    } else if facts.owner == wk::ulong() {
        (Ty::ULong, wk::ulong_range())
    } else {
        return None;
    };
    (facts.is_operator
        && !facts.is_property
        && facts.params == [element]
        && facts.ret == Ty::obj_name(range))
    .then_some(MemberRealization::RangeConstruction { open_end })
}

/// A `UInt`/`ULong` member kotlinc realizes without calling or inlining the stdlib declaration.
///
/// `CompareTo`, `Divide`, `Remainder` and `ToString` are the JDK's unsigned methods on the carrier.
/// The bitwise members are the carrier primitive opcode. `LogicalShiftRight` is `UInt.shr` /
/// `ULong.shr`: a logical shift, not the arithmetic `shr` of a signed integer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnsignedMemberOperation {
    CompareTo,
    Divide,
    Remainder,
    ToString,
}

/// The unsigned value class an [`UnsignedMemberOperation`] is declared on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnsignedElement {
    UInt,
    ULong,
}

impl UnsignedElement {
    fn ty(self) -> Ty {
        match self {
            Self::UInt => Ty::UInt,
            Self::ULong => Ty::ULong,
        }
    }
}

/// The scalar type of an exact unsigned `toString(): String` declaration.
///
/// Decimal conversion applies to all four unsigned widths independently of the binary-operation
/// realization below. The provider has already authenticated this qualified declaration owner.
pub(crate) fn unsigned_to_string_type(facts: &BuiltinMemberDeclaration<'_>) -> Option<Ty> {
    if facts.name != "toString"
        || !facts.params.is_empty()
        || facts.ret != Ty::String
        || facts.is_property
        || facts.is_operator
        || facts.is_infix
    {
        return None;
    }
    let ty = crate::types::builtin_semantic(facts.owner)?;
    ty.is_unsigned().then_some(ty)
}

/// The unsigned value class and operation of an exact `UInt`/`ULong` declaration:
/// `compareTo(same): Int`, `div(same): same` and `rem(same): same` as operators, and
/// `toString(): String`. Any other overload, including the mixed-width ones, stays ordinary.
pub(crate) fn unsigned_member_operation(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<(UnsignedElement, UnsignedMemberOperation)> {
    use crate::types::wk;
    let class = if facts.owner == wk::uint() {
        UnsignedElement::UInt
    } else if facts.owner == wk::ulong() {
        UnsignedElement::ULong
    } else {
        return None;
    };
    let element = class.ty();
    if facts.is_property || facts.is_infix {
        return None;
    }
    let binary = facts.is_operator && facts.params == [element];
    let operation = match facts.name {
        "compareTo" if binary && facts.ret == Ty::Int => UnsignedMemberOperation::CompareTo,
        "div" if binary && facts.ret == element => UnsignedMemberOperation::Divide,
        "rem" if binary && facts.ret == element => UnsignedMemberOperation::Remainder,
        "toString" if unsigned_to_string_type(facts) == Some(element) => {
            UnsignedMemberOperation::ToString
        }
        _ => return None,
    };
    Some((class, operation))
}

/// `String.compareTo(other: String): Int`, by its exact declaration. Only a provider whose
/// strings a target lays out itself realizes it as [`CompilerIntrinsic::StringCompare`]; a JVM
/// string is a platform class whose own `compareTo` a call reaches.
pub(crate) fn string_compare_intrinsic(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<CompilerIntrinsic> {
    is_string_compare(facts).then_some(CompilerIntrinsic::StringCompare)
}

/// Whether the declaration is `String.compareTo(other: String): Int`.
fn is_string_compare(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    facts.owner == crate::types::wk::string()
        && facts.name == "compareTo"
        && !facts.is_property
        && !facts.is_infix
        && facts.params == [Ty::String]
        && facts.ret == Ty::Int
}

/// `String.subSequence(startIndex: Int, endIndex: Int): CharSequence`, by its exact declaration.
/// Only a provider whose strings a target lays out itself realizes it as
/// [`CompilerIntrinsic::StringSubSequence`]; a JVM string is a platform class whose own
/// `subSequence` a call reaches.
pub(crate) fn string_sub_sequence_intrinsic(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<CompilerIntrinsic> {
    (facts.owner == crate::types::wk::string()
        && facts.name == "subSequence"
        && !facts.is_property
        && !facts.is_infix
        && !facts.is_operator
        && facts.params == [Ty::Int, Ty::Int]
        && facts.ret == Ty::obj_name(crate::types::wk::char_sequence()))
    .then_some(CompilerIntrinsic::StringSubSequence)
}

/// The binary bit combinations shared by constant evaluation and runtime realization.
#[derive(Clone, Copy)]
pub(crate) enum UnsignedBitwiseCombination {
    And,
    Or,
    Xor,
}

pub(crate) fn unsigned_bitwise_combination(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<UnsignedBitwiseCombination> {
    let element = unsigned_bitwise_element(facts)?;
    if !facts.is_infix || facts.params != [element] {
        return None;
    }
    Some(match facts.name {
        "and" => UnsignedBitwiseCombination::And,
        "or" => UnsignedBitwiseCombination::Or,
        "xor" => UnsignedBitwiseCombination::Xor,
        _ => return None,
    })
}

fn unsigned_bitwise_element(facts: &BuiltinMemberDeclaration<'_>) -> Option<Ty> {
    use crate::types::wk;
    let element = if facts.owner == wk::uint() {
        Ty::UInt
    } else if facts.owner == wk::ulong() {
        Ty::ULong
    } else {
        return None;
    };
    (!facts.is_property && facts.ret == element).then_some(element)
}

/// The primitive operation implemented by one exact unsigned bitwise member signature.
pub(crate) fn unsigned_bitwise_intrinsic(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<CompilerIntrinsic> {
    unsigned_bitwise_element(facts)?;
    match facts.name {
        "shl" | "shr" if facts.is_infix && facts.params == [Ty::Int] => {
            Some(if facts.name == "shl" {
                CompilerIntrinsic::PrimitiveShiftLeft
            } else {
                CompilerIntrinsic::PrimitiveUnsignedShiftRight
            })
        }
        "inv" if !facts.is_infix && facts.params.is_empty() => {
            Some(CompilerIntrinsic::PrimitiveBitNot)
        }
        _ => Some(match unsigned_bitwise_combination(facts)? {
            UnsignedBitwiseCombination::And => CompilerIntrinsic::PrimitiveBitAnd,
            UnsignedBitwiseCombination::Or => CompilerIntrinsic::PrimitiveBitOr,
            UnsignedBitwiseCombination::Xor => CompilerIntrinsic::PrimitiveBitXor,
        }),
    }
}

fn range_construction(facts: &BuiltinMemberDeclaration<'_>) -> Option<MemberRealization> {
    let open_end = match facts.name {
        "rangeTo" => false,
        "rangeUntil" => true,
        _ => return None,
    };
    if !facts.is_operator || facts.params.len() != 1 {
        return None;
    }
    let result = range_result(
        owner_scalar(facts.owner)?,
        signature_scalar(facts.params[0])?,
    )?;
    (facts.ret == result).then_some(MemberRealization::RangeConstruction { open_end })
}

/// Semantic operand carriers `(receiver, argument)` of an exact primitive binary builtin. Arithmetic
/// and bitwise declarations expose the carrier/result type after Kotlin numeric promotion
/// (`Long.minus(Int)` returns `Long`, so both operands of the primitive subtraction are `Long`).
/// Shift declarations deliberately keep their count parameter distinct (`Long.shl(Int)`).
pub fn primitive_binary_operands(
    intrinsic: CompilerIntrinsic,
    parameter: Ty,
    result: Ty,
) -> Option<(Ty, Ty)> {
    let result = result.canonical_semantic().non_null();
    match intrinsic {
        CompilerIntrinsic::PrimitiveShiftLeft
        | CompilerIntrinsic::PrimitiveShiftRight
        | CompilerIntrinsic::PrimitiveUnsignedShiftRight => {
            Some((result, parameter.canonical_semantic().non_null()))
        }
        CompilerIntrinsic::PrimitiveBinary(..)
        | CompilerIntrinsic::PrimitiveBitAnd
        | CompilerIntrinsic::PrimitiveBitOr
        | CompilerIntrinsic::PrimitiveBitXor => Some((result, result)),
        _ => None,
    }
}

/// Common comparison carrier of an exact builtin scalar `compareTo`: `Char` compares as `Int`,
/// `Boolean` as itself, numeric operands at their promoted type (`Int.compareTo(Long)` compares
/// `Long`s).
pub fn primitive_compare_operand(receiver: Ty, parameter: Ty) -> Option<Ty> {
    let receiver = receiver
        .canonical_semantic()
        .range_operand_bound()
        .non_null();
    let parameter = parameter.canonical_semantic().non_null();
    if receiver == Ty::Boolean && parameter == Ty::Boolean {
        Some(Ty::Boolean)
    } else if receiver == Ty::Char && parameter == Ty::Char {
        Some(Ty::Int)
    } else {
        Ty::promote(receiver, parameter)
    }
}

/// The `next()` a `kotlin.collections` primitive iterator declares (`IntIterator.next(): Int`),
/// which a target may realize through the iterator's unboxed element operation.
pub(crate) fn primitive_iterator_next(
    facts: &BuiltinMemberDeclaration<'_>,
) -> Option<MemberRealization> {
    (facts.name == "next"
        && facts.is_operator
        && !facts.is_property
        && facts.params.is_empty()
        && crate::types::wk::primitive_iterator_element(facts.owner) == Some(facts.ret))
    .then_some(MemberRealization::Intrinsic(
        CompilerIntrinsic::PrimitiveIteratorNext,
    ))
}

/// The members an array classifier declares for its elements and length (`IntArray.get(Int): Int`,
/// `Array<T>.set(Int, T)`, `val size: Int`). No platform class implements them; the declaration
/// itself is the array operation. A reference array's element is its classifier's type parameter.
fn array_access(facts: &BuiltinMemberDeclaration<'_>) -> Option<CompilerIntrinsic> {
    let array = Ty::obj_name(facts.owner);
    if !array.is_array() {
        return None;
    }
    if facts.is_property {
        return (facts.name == "size" && facts.params.is_empty() && facts.ret == Ty::Int)
            .then_some(CompilerIntrinsic::ArraySize);
    }
    if !facts.is_operator {
        return None;
    }
    let element = |ty: Ty| {
        if array.is_reference_array() {
            ty.is_ty_param()
        } else {
            array.array_elem() == Some(ty)
        }
    };
    match (facts.name, facts.params) {
        ("get", [Ty::Int]) if element(facts.ret) => Some(CompilerIntrinsic::ArrayGet),
        ("set", [Ty::Int, value]) if facts.ret == Ty::Unit && element(*value) => {
            Some(CompilerIntrinsic::ArraySet)
        }
        _ => None,
    }
}

/// Whether the declaration is a scalar primitive conversion (`toByte`..`toChar`) or unsigned
/// carrier conversion (`UInt.toInt`, `ULong.toLong`).
pub(crate) fn is_numeric_conversion(facts: &BuiltinMemberDeclaration<'_>) -> bool {
    let scalar_conversion = facts.params.is_empty()
        && owner_scalar(facts.owner).is_some_and(|scalar| scalar != Scalar::Boolean)
        && conversion_result(facts.name) == Some(facts.ret);
    scalar_conversion || unsigned_carrier_conversion(facts)
}

/// Attach a compiler realization only to an exact normalized builtin declaration.
pub(crate) fn realization(facts: BuiltinMemberDeclaration<'_>) -> MemberRealization {
    if let Some(intrinsic) = array_access(&facts) {
        return MemberRealization::Intrinsic(intrinsic);
    }
    if facts.is_property {
        return MemberRealization::Dispatch;
    }

    if let Some(intrinsic) = primitive_binary(&facts) {
        return MemberRealization::Intrinsic(intrinsic);
    }
    if let Some(intrinsic) = primitive_compare(&facts) {
        return MemberRealization::Intrinsic(intrinsic);
    }
    if let Some(intrinsic) = primitive_bit_operation(&facts) {
        return MemberRealization::Intrinsic(intrinsic);
    }

    let receiver = owner_scalar(facts.owner);
    if let Some(operation) = primitive_unary_operation(&facts) {
        return MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveUnary(operation));
    }

    if is_numeric_conversion(&facts) {
        return MemberRealization::Intrinsic(CompilerIntrinsic::NumericConversion);
    }

    if facts.name == "hashCode"
        && facts.params.is_empty()
        && facts.ret == Ty::Int
        && receiver.is_some()
    {
        return MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveHashCode);
    }

    if facts.name == "equals"
        && facts.params == [Ty::nullable(Ty::obj("kotlin/Any"))]
        && facts.ret == Ty::Boolean
        && receiver.is_some()
    {
        return MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveEquals);
    }

    if is_boolean_not(&facts) {
        return MemberRealization::Intrinsic(CompilerIntrinsic::BooleanNot);
    }

    if is_string_plus_member_declaration(&facts) {
        return MemberRealization::Intrinsic(CompilerIntrinsic::StringPlus);
    }

    if facts.owner.matches("kotlin/String")
        && facts.name == "get"
        && facts.is_operator
        && facts.params == [Ty::Int]
        && facts.ret == Ty::Char
        && facts
            .annotations
            .contains(&crate::types::wk::intrinsic_const_evaluation())
    {
        return MemberRealization::Intrinsic(CompilerIntrinsic::StringGet);
    }

    // kotlinc's `FlattenStringConcatenationLowering` turns `toString()` on a primitive receiver into
    // a one-argument string concatenation: the value's string conversion, as `Any?.toString()` is.
    if facts.name == "toString"
        && facts.params.is_empty()
        && facts.ret == Ty::String
        && receiver.is_some()
    {
        return MemberRealization::Intrinsic(CompilerIntrinsic::NullableAnyToString);
    }

    if let Some(realization) = primitive_iterator_next(&facts) {
        return realization;
    }

    match range_construction(&facts) {
        Some(realization) => realization,
        None => MemberRealization::Dispatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    fn facts<'a>(
        owner: &'a str,
        name: &'a str,
        params: &'a [Ty],
        ret: Ty,
    ) -> BuiltinMemberDeclaration<'a> {
        BuiltinMemberDeclaration {
            owner: type_name(owner),
            name,
            params,
            ret,
            is_property: false,
            is_operator: true,
            is_infix: false,
            annotations: &[],
        }
    }

    #[test]
    fn string_get_requires_the_metadata_intrinsic_annotation() {
        assert_eq!(
            realization(facts("kotlin/String", "get", &[Ty::Int], Ty::Char)),
            MemberRealization::Dispatch
        );

        let annotations = [crate::types::wk::intrinsic_const_evaluation()];
        let mut declaration = facts("kotlin/String", "get", &[Ty::Int], Ty::Char);
        declaration.annotations = &annotations;
        assert_eq!(
            realization(declaration),
            MemberRealization::Intrinsic(CompilerIntrinsic::StringGet)
        );
    }

    #[test]
    fn string_sub_sequence_is_the_exact_string_declaration() {
        let sequence = Ty::obj_name(crate::types::wk::char_sequence());
        let mut slice = facts(
            "kotlin/String",
            "subSequence",
            &[Ty::Int, Ty::Int],
            sequence,
        );
        slice.is_operator = false;
        assert_eq!(
            string_sub_sequence_intrinsic(&slice),
            Some(CompilerIntrinsic::StringSubSequence)
        );
        let other_owner = BuiltinMemberDeclaration {
            owner: type_name("kotlin/text/StringBuilder"),
            ..slice
        };
        assert_eq!(string_sub_sequence_intrinsic(&other_owner), None);
        let other_shape = BuiltinMemberDeclaration {
            params: &[Ty::Int],
            ..slice
        };
        assert_eq!(string_sub_sequence_intrinsic(&other_shape), None);
    }

    #[test]
    fn array_access_requires_the_array_declaration_signature() {
        let element = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        assert_eq!(
            realization(facts("kotlin/IntArray", "get", &[Ty::Int], Ty::Int)),
            MemberRealization::Intrinsic(CompilerIntrinsic::ArrayGet)
        );
        assert_eq!(
            realization(facts("kotlin/Array", "get", &[Ty::Int], element)),
            MemberRealization::Intrinsic(CompilerIntrinsic::ArrayGet)
        );
        assert_eq!(
            realization(facts(
                "kotlin/ByteArray",
                "set",
                &[Ty::Int, Ty::Byte],
                Ty::Unit
            )),
            MemberRealization::Intrinsic(CompilerIntrinsic::ArraySet)
        );
        assert_eq!(
            realization(facts("kotlin/Array", "set", &[Ty::Int, element], Ty::Unit)),
            MemberRealization::Intrinsic(CompilerIntrinsic::ArraySet)
        );
        for declaration in [
            facts("kotlin/IntArray", "get", &[Ty::Long], Ty::Int),
            facts("kotlin/IntArray", "get", &[Ty::Int], Ty::Long),
            facts("kotlin/ByteArray", "set", &[Ty::Int, Ty::Int], Ty::Unit),
            facts("kotlin/Array", "get", &[Ty::Int], Ty::Int),
            facts("sample/IntBox", "get", &[Ty::Int], Ty::Int),
        ] {
            assert_eq!(realization(declaration), MemberRealization::Dispatch);
        }
        let mut plain = facts("kotlin/IntArray", "get", &[Ty::Int], Ty::Int);
        plain.is_operator = false;
        assert_eq!(realization(plain), MemberRealization::Dispatch);

        let mut size = facts("kotlin/CharArray", "size", &[], Ty::Int);
        size.is_property = true;
        size.is_operator = false;
        assert_eq!(
            realization(size),
            MemberRealization::Intrinsic(CompilerIntrinsic::ArraySize)
        );
        let mut length = facts("kotlin/CharArray", "length", &[], Ty::Int);
        length.is_property = true;
        assert_eq!(realization(length), MemberRealization::Dispatch);
    }

    #[test]
    fn scalar_operation_requires_the_complete_normalized_signature() {
        assert_eq!(
            realization(facts("kotlin/Int", "plus", &[Ty::Long], Ty::Long)),
            MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveBinary(
                PrimitiveBinaryIntrinsic::Add,
                None
            ))
        );
        assert_eq!(
            realization(facts("sample/Counter", "plus", &[Ty::Int], Ty::Int)),
            MemberRealization::Dispatch
        );
        assert_eq!(
            realization(facts(
                "kotlin/Int",
                "plus",
                &[Ty::obj("sample/Counter")],
                Ty::Int,
            )),
            MemberRealization::Dispatch
        );
        assert_eq!(
            realization(facts(
                "kotlin/Int",
                "plus",
                &[Ty::nullable(Ty::Int)],
                Ty::Int,
            )),
            MemberRealization::Dispatch
        );
        assert_eq!(
            realization(facts("kotlin/Int", "plus", &[Ty::Long], Ty::Int)),
            MemberRealization::Dispatch
        );
    }

    #[test]
    fn unsigned_operation_requires_the_exact_unsigned_declaration() {
        assert_eq!(
            unsigned_member_operation(&facts("kotlin/UInt", "compareTo", &[Ty::UInt], Ty::Int)),
            Some((UnsignedElement::UInt, UnsignedMemberOperation::CompareTo))
        );
        assert_eq!(
            unsigned_member_operation(&facts("kotlin/ULong", "rem", &[Ty::ULong], Ty::ULong)),
            Some((UnsignedElement::ULong, UnsignedMemberOperation::Remainder))
        );
        assert_eq!(
            unsigned_member_operation(&BuiltinMemberDeclaration {
                is_operator: false,
                ..facts("kotlin/UInt", "toString", &[], Ty::String)
            }),
            Some((UnsignedElement::UInt, UnsignedMemberOperation::ToString))
        );
        // A mixed-width overload, a non-operator binary, a foreign owner and a wrong result all
        // stay ordinary declarations.
        assert_eq!(
            unsigned_member_operation(&facts("kotlin/UInt", "compareTo", &[Ty::ULong], Ty::Int)),
            None
        );
        assert_eq!(
            unsigned_member_operation(&BuiltinMemberDeclaration {
                is_operator: false,
                ..facts("kotlin/UInt", "div", &[Ty::UInt], Ty::UInt)
            }),
            None
        );
        assert_eq!(
            unsigned_member_operation(&facts("sample/Counter", "div", &[Ty::UInt], Ty::UInt)),
            None
        );
        assert_eq!(
            unsigned_member_operation(&facts("kotlin/UInt", "div", &[Ty::UInt], Ty::ULong)),
            None
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_operator: false,
                is_infix: true,
                ..facts("kotlin/UInt", "and", &[Ty::UInt], Ty::UInt)
            }),
            Some(CompilerIntrinsic::PrimitiveBitAnd)
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_infix: true,
                ..facts("kotlin/ULong", "shr", &[Ty::Int], Ty::ULong)
            }),
            Some(CompilerIntrinsic::PrimitiveUnsignedShiftRight)
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_operator: false,
                ..facts("kotlin/UInt", "inv", &[], Ty::UInt)
            }),
            Some(CompilerIntrinsic::PrimitiveBitNot)
        );
        // A non-infix bitwise spelling, a shift whose count is not `Int`, a foreign unsigned
        // class and a wrong result stay ordinary declarations and therefore keep their inline body.
        assert_eq!(
            unsigned_bitwise_intrinsic(&facts("kotlin/UInt", "or", &[Ty::UInt], Ty::UInt)),
            None
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_infix: true,
                ..facts("kotlin/UInt", "shl", &[Ty::UInt], Ty::UInt)
            }),
            None
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_infix: true,
                ..facts("kotlin/UByte", "and", &[Ty::UByte], Ty::UByte)
            }),
            None
        );
        assert_eq!(
            unsigned_bitwise_intrinsic(&BuiltinMemberDeclaration {
                is_infix: true,
                ..facts("kotlin/UInt", "xor", &[Ty::UInt], Ty::Int)
            }),
            None
        );
    }

    #[test]
    fn unsigned_carrier_conversion_requires_the_exact_builtin_signature() {
        for declaration in [
            facts("kotlin/UByte", "toByte", &[], Ty::Byte),
            facts("kotlin/UShort", "toShort", &[], Ty::Short),
            facts("kotlin/UInt", "toInt", &[], Ty::Int),
            facts("kotlin/ULong", "toLong", &[], Ty::Long),
        ] {
            assert_eq!(
                realization(declaration),
                MemberRealization::Intrinsic(CompilerIntrinsic::NumericConversion)
            );
        }

        for declaration in [
            facts("sample/UInt", "toInt", &[], Ty::Int),
            facts("kotlin/UInt", "toInt", &[Ty::Int], Ty::Int),
            facts("kotlin/UInt", "toLong", &[], Ty::Long),
            facts("kotlin/ULong", "toLong", &[], Ty::Int),
            facts("kotlin/UByte", "toShort", &[], Ty::Short),
            facts("kotlin/UShort", "toByte", &[], Ty::Byte),
            facts("sample/UShort", "toShort", &[], Ty::Short),
        ] {
            assert_eq!(realization(declaration), MemberRealization::Dispatch);
        }
    }

    #[test]
    fn range_construction_requires_a_builtin_range_signature() {
        assert_eq!(
            realization(facts(
                "kotlin/Short",
                "rangeTo",
                &[Ty::Byte],
                Ty::obj("kotlin/ranges/IntRange"),
            )),
            MemberRealization::RangeConstruction { open_end: false }
        );
        assert_eq!(
            realization(facts(
                "sample/Bound",
                "rangeTo",
                &[Ty::obj("sample/Bound")],
                Ty::obj("sample/Span"),
            )),
            MemberRealization::Dispatch
        );
        assert_eq!(
            realization(facts(
                "kotlin/Int",
                "rangeTo",
                &[Ty::Int],
                Ty::obj("sample/Span"),
            )),
            MemberRealization::Dispatch
        );
    }
}
