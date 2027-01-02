//! A string built over `null` is no constant for the operation that reads it: kotlinc compares it
//! at run time (`Intrinsics.areEqual`) while the concatenation itself still merges into one
//! literal. A string built over a number is folded as before.

use super::common;

#[test]
fn a_string_built_over_null_is_compared_at_run_time() {
    let source = include_str!("box_regressions/StringBuiltOverNullIsNoOperandOfAComparison.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}

#[test]
fn the_comparison_is_byte_identical_to_kotlinc() {
    let source = include_str!("box_regressions/StringBuiltOverNullIsNoOperandOfAComparison.kt");
    common::assert_classes_identical_to_kotlinc(
        "NullStringComparison",
        source,
        &["NullStringComparisonKt"],
    );
}
