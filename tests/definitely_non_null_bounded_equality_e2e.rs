//! Equality on a `T & Any` value over a nullable scalar bound compares the box, as kotlinc does.

use super::common;

#[test]
fn equality_of_a_definitely_non_null_bounded_value_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "DefinitelyNonNullBoundedEquality",
        include_str!("box_regressions/definitelyNonNullBoundedEquality.kt"),
        &["DefinitelyNonNullBoundedEqualityKt"],
    );
}
