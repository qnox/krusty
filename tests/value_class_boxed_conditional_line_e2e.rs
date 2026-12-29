//! A conditional whose value is boxed for a local of a supertype. Classes are compared byte for
//! byte with kotlinc's, line numbers included.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBoxedConditionalLine.kt");

#[test]
fn a_boxed_conditional_marks_its_line_before_the_box_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassBoxedConditionalLine",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassBoxedConditionalLineKt", "Count", "Name"],
    );
}
