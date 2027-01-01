//! A discarded conditional with an `else` coerces each branch to `Unit` where it is produced, so a
//! value class result is boxed before the drop. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/discardedConditionalBoxesValueClassBranch.kt");

#[test]
fn a_discarded_conditional_boxes_a_value_class_branch_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "DiscardedConditionalValueClassBox",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["DiscardedConditionalValueClassBoxKt", "Id"],
    );
}
