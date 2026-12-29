//! A conditional that merges a suspend call's value class with a carrier boxes the joined value.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassSuspendBranches.kt");
const ELVIS_ANY: &str = include_str!("box_regressions/valueClassSuspendElvisAny.kt");

#[test]
fn a_suspend_value_class_beside_a_carrier_is_merged_as_a_box() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassSuspendBranches",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassSuspendBranchesKt", "Count"],
    );
}

/// An elvis into a supertype boxes in another place than kotlinc's, over a suspend call, so only
/// what it prints is compared here.
#[test]
fn a_suspend_value_class_elvis_into_a_supertype_prints_as_the_box() {
    assert_eq!(
        common::compile_and_run_with_stdlib(
            &ELVIS_ANY.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
            "SuspendValueClassElvis"
        ),
        Some("OK".to_string())
    );
}
