//! Where kotlinc boxes a value class in each branch of a conditional, krusty does too.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassBoxedPerBranch.kt");

#[test]
fn a_conditional_boxes_each_branch_where_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassBoxedPerBranch",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassBoxedPerBranchKt", "Count", "Label", "Step"],
    );
}
