//! A value class merged with a branch that never returns is boxed as that class, as kotlinc does.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBesideDivergingBranch.kt");

#[test]
fn a_value_class_beside_a_diverging_branch_boxes_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassBesideDivergingBranch",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassBesideDivergingBranchKt", "Count"],
    );
}
