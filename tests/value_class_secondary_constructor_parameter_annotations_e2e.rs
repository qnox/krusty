//! A secondary constructor taking a value class is private on the JVM and reached through a
//! `DefaultConstructorMarker` accessor, which kotlinc gives the constructor's parameter
//! annotations.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/valueClassSecondaryConstructorParameterAnnotations.kt");

#[test]
fn value_class_constructor_accessors_carry_parameter_annotations_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "valueClassSecondaryConstructorParameterAnnotations",
        PROGRAM,
        &["Holder", "Outer$Entry"],
    );
}
