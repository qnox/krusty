//! `==` between values of a type parameter bounded by a nullable floating type is IEEE 754 equality.

use super::common;

#[test]
fn floating_equality_of_a_nullable_bounded_type_parameter_matches_kotlinc() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/floatingEqualityOfANullableBoundedTypeParameter.kt"),
        "FloatingEqualityOfANullableBoundedTypeParameter",
    );
}
