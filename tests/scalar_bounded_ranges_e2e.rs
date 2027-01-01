//! A value of a type parameter bounded by a builtin scalar is read at its bound by a range, which
//! converts nothing, so kotlinc copies it to no temporary. The shared portable regression is
//! compared whole, byte for byte.

use super::common;

#[test]
fn ranges_over_a_value_bounded_by_a_scalar_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "RangesOverBoundedValues",
        include_str!("box_regressions/rangesOverBoundedValues.kt"),
        &["RangesOverBoundedValuesKt"],
    );
}
