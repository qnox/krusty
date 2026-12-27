//! A numeric conversion of a platform-typed boxed receiver unboxes it through its own scalar
//! accessor and then converts (`Long!.toInt()` is `Number.longValue` then `l2i`), as kotlinc does.
//! The shared portable regression is compared whole, byte for byte.

use super::common;

#[test]
fn numeric_conversion_of_a_boxed_receiver_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "BoxedNumericConversion",
        include_str!("box_regressions/boxedNumericConversionReceiver.kt"),
        &["BoxedNumericConversionKt"],
    );
}

#[test]
fn numeric_conversion_of_a_held_java_wrapper_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "BoxedNumericConversionJavaWrapper",
        include_str!("box_regressions/boxedNumericConversionJavaWrapper.kt"),
        &["BoxedNumericConversionJavaWrapperKt", "Held"],
    );
}
