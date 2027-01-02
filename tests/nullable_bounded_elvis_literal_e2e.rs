//! A literal fallback of an elvis over a value of a scalar-bounded type parameter is that scalar,
//! never the type parameter. The shared portable regression is compared whole, byte for byte.

use super::common;

#[test]
fn a_literal_fallback_over_a_scalar_bounded_value_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ElvisOverNullableBoundedScalarInString",
        include_str!("box_regressions/elvisOverNullableBoundedScalarInString.kt"),
        &["ElvisOverNullableBoundedScalarInStringKt"],
    );
}
