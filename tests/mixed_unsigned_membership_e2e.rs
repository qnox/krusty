//! Membership of an unsigned value in a range of another unsigned width is compiled like kotlinc's
//! `RangeContainsLowering`: every operand is converted once to the common unsigned type
//! with its inline `toUInt()`/`toULong()` and compared with `0 <= x.compareTo(low) &&
//! x.compareTo(high) <= 0`, instead of calling the stdlib `contains` overload on a constructed
//! range. A second clause that converts its bound is marked on its line before its first instruction.

use super::common;

const FUNCTIONS: &str = r#"
fun ubUi(x: UByte, a: UInt, b: UInt) = x in a..b
fun uiUb(x: UInt, a: UByte, b: UByte) = x in a..b
fun usUl(x: UShort, a: ULong, b: ULong) = x in a..b
fun ulUi(x: ULong, a: UInt, b: UInt) = x in a..b
fun ubUsNot(x: UByte, a: UShort, b: UShort) = x !in a..b
fun constantBounds(x: ULong) = x in UInt.MIN_VALUE..UInt.MAX_VALUE
fun literalBounds(x: ULong) = x in 0U..1U
fun ulUl(x: ULong, a: ULong, b: ULong) = x in a..b
fun <T : UInt> containsGenericValue(x: T, a: ULong, b: ULong) = x in a..b
fun <T : UInt> containsGenericBounds(x: ULong, a: T, b: T) = x in a..b
fun <T : UInt, U : T> containsChainedBound(x: U, a: ULong, b: ULong) = x in a..b
"#;

#[test]
fn mixed_unsigned_membership_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "MixedUnsignedMembership",
        FUNCTIONS,
        &["MixedUnsignedMembershipKt"],
    );
}

#[test]
fn mixed_unsigned_membership_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/MixedUnsignedMembership.kt"),
        "mixed_unsigned_membership",
    );
}
