//! kotlinc binds each value an inline lambda captures to a local of the inlining call unless the
//! value is already one. A suspend lambda's captured values are fields, and that includes the
//! shared `Ref` holder of a `var` the lambda changes: `statuses[calls].also { calls++ }` copies
//! the holder once, so the `it` and marker locals follow it.
use super::common;

const SOURCE: &str = include_str!("box_regressions/SuspendLambdaSharedCaptureCopy.kt");

#[test]
fn a_suspend_lambda_copies_the_shared_holder_of_a_captured_var_for_an_inline_lambda() {
    common::assert_class_code_matches_kotlinc(
        "SuspendLambdaSharedCaptureCopy",
        SOURCE,
        "SuspendLambdaSharedCaptureCopyKt",
    );
    // The copy lives in the inner suspend lambda's `invokeSuspend`, not in the file facade.
    common::assert_class_code_matches_kotlinc(
        "SuspendLambdaSharedCaptureCopy",
        SOURCE,
        "SuspendLambdaSharedCaptureCopyKt$run1$1$1",
    );
}
