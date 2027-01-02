//! A `super` call made from a lambda reads a value class result as the member itself would.

use super::common;

#[test]
fn a_super_call_in_a_lambda_reads_a_value_class_result_as_kotlinc_does() {
    let source = include_str!("box_regressions/superCallValueClassInLambda.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    common::assert_classes_identical_to_kotlinc(
        "superCallValueClassInLambda",
        &source,
        &["B", "C"],
    );
}
