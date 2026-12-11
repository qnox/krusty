//! Membership of an unsigned value in a range of another unsigned width is compiled like kotlinc's
//! `RangeContainsLowering`: every operand is converted once to the common unsigned type
//! with its inline `toUInt()`/`toULong()` and compared with `0 <= x.compareTo(low) &&
//! x.compareTo(high) <= 0`, instead of calling the stdlib `contains` overload on a constructed
//! range. A second clause that converts its bound is marked on its line before its first instruction.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/MixedUnsignedMembership.kt");

#[test]
fn mixed_unsigned_membership_is_byte_identical_to_kotlinc() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "MixedUnsignedMembership",
        PROGRAM,
        &["MixedUnsignedMembershipKt"],
    );
}

#[test]
fn mixed_unsigned_membership_runs_like_kotlinc() {
    common::expect_box_same_as_kotlinc(PROGRAM, "mixed_unsigned_membership");
}
