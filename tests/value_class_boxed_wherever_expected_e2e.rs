//! A value class is boxed wherever the expected type isn't that class, whatever form yields it.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBoxedWhereverExpected.kt");

#[test]
fn a_value_class_is_boxed_wherever_the_expected_type_is_not_that_class() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassBoxedWhereverExpected",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassBoxedWhereverExpectedKt",
            "Id",
            "Name",
            "Wide",
            "Held",
            "Shelf",
        ],
    );
}
