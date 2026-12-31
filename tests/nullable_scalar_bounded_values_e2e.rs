//! A value of a type parameter bounded by a nullable scalar keeps its box when it is narrowed to
//! `T & Any`, as kotlinc keeps it. The shared portable regression is compared whole, byte for
//! byte.

use super::common;

#[test]
fn values_bounded_by_a_nullable_scalar_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "NullableScalarBoundedValues",
        include_str!("box_regressions/nullableScalarBoundedValues.kt"),
        &["NullableScalarBoundedValuesKt"],
    );
}
