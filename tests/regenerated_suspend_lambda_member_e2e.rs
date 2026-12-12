//! A suspend lambda `crossinline`d into an anonymous object's suspend member runs inside the
//! object kotlinc regenerates at the call. The copy has no captured field, the facade keeps only
//! its own members, and the member binds the lambda's continuation as its `$completion`, stores the
//! invoke's operands last first (narrowing the erased argument as it reaches the top of the stack),
//! and keeps the `InlineMarker.mark(AFTER_INLINE_SUSPEND)` the `$$forInline` body wrote.
//!
//! PLATFORM-SPECIFIC: only the byte-for-byte comparison is the JVM class files'; the program is
//! the shared box regression `regeneratedSuspendLambdaMember.kt`, which every lane runs.

use super::common;

const SOURCE: &str = include_str!("box_regressions/regeneratedSuspendLambdaMember.kt");

#[test]
fn a_regenerated_object_runs_the_spliced_suspend_lambda_as_kotlinc_does() {
    common::assert_classes_identical_to_kotlinc(
        "CopiedSuspendMember",
        SOURCE,
        &[
            "CopiedSuspendMemberKt",
            "CopiedSuspendMemberKt$check$$inlined$collect$1",
            "CopiedSuspendMemberKt$collect$2",
            "CopiedSuspendMemberKt$collect$2$emit$1",
            "CopiedSuspendMemberKt$box$block$1",
        ],
    );
}
