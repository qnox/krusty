//! A suspend call's value class box, merged by a `try` or `if` or handed on by a suspend lambda.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassSuspendResultMerges.kt");

#[test]
fn a_suspend_value_class_result_is_merged_and_handed_on_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassSuspendResultMerges",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassSuspendResultMergesKt",
            "V",
            "ValueClassSuspendResultMergesKt$box$got$1",
            "ValueClassSuspendResultMergesKt$box$got$2",
            "ValueClassSuspendResultMergesKt$box$got$3",
            "ValueClassSuspendResultMergesKt$box$got$4",
            "ValueClassSuspendResultMergesKt$box$got$5",
            "ValueClassSuspendResultMergesKt$box$got$6",
            "ValueClassSuspendResultMergesKt$chosen$1",
            "ValueClassSuspendResultMergesKt$triedBoth$1",
            "ValueClassSuspendResultMergesKt$triedFirst$1",
            "ValueClassSuspendResultMergesKt$triedSecond$1",
        ],
    );
}
