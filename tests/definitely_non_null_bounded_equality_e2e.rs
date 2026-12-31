//! Equality on a `T & Any` value over a nullable scalar bound compares the box, as kotlinc does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/definitelyNonNullBoundedEquality.kt");

#[test]
fn equality_of_a_definitely_non_null_bounded_value_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "DefinitelyNonNullBoundedEquality",
        PROGRAM,
        &["DefinitelyNonNullBoundedEqualityKt"],
    );
}

#[test]
fn a_definitely_non_null_bounded_value_compares_its_box_on_native() {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    common::expect_box_ok_with_stdlib(PROGRAM, "DefinitelyNonNullBoundedEquality");
    common::expect_native_box(PROGRAM, "DefinitelyNonNullBoundedEquality", "OK");
}
