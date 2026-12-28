//! kotlinc binds every value an inline lambda captures to a local of the inlining call unless the
//! value already is one. A suspend lambda's captures are fields of its class, so each inline
//! expansion in its body reads a copy taken once, after the call's operands and before the
//! lambda's own parameters are bound.
use super::common;

const SOURCE: &str = include_str!("box_regressions/SuspendLambdaCapturedCopies.kt");

#[test]
fn an_inline_lambda_in_a_suspend_lambda_reads_local_copies_of_its_captured_fields() {
    for class in [
        "Box$message$1",
        "SuspendLambdaCapturedCopiesKt$lengths$1",
        "SuspendLambdaCapturedCopiesKt$twice$1",
    ] {
        common::assert_class_code_matches_kotlinc("SuspendLambdaCapturedCopies", SOURCE, class);
    }
}
