//! A comparison of a nullable unsigned variable with a computed value holds only the computed
//! value in a temporary, as kotlinc does. The shared portable regression is compared whole, byte
//! for byte.

use super::common;

#[test]
fn comparisons_of_a_nullable_unsigned_variable_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ComparisonsWithNullableUnsigned",
        include_str!("box_regressions/comparisonsWithNullableUnsigned.kt"),
        &["ComparisonsWithNullableUnsignedKt"],
    );
}
