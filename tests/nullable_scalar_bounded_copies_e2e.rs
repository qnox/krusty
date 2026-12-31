//! A copy, `when` subject or elvis of a value of a type parameter bounded by a nullable scalar is
//! represented as the parameter is, as kotlinc represents `T & Any`. The shared portable
//! regression is compared whole, byte for byte.

use super::common;

#[test]
fn copies_of_values_bounded_by_a_nullable_scalar_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "NullableScalarBoundedCopies",
        include_str!("box_regressions/nullableScalarBoundedCopies.kt"),
        &["NullableScalarBoundedCopiesKt"],
    );
}
