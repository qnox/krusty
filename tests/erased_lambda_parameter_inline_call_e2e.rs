//! A lambda converted to a Java functional interface over a type variable reads its erased
//! parameter through a cast node, so an inlined `println(value)` takes the parameter ahead of the
//! call's receiver. Classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str =
    include_str!("box_regressions/erasedLambdaParameterIsNotAPlainLocalForInlineCall.kt");

#[test]
fn an_erased_lambda_parameter_is_evaluated_before_the_inlined_call() {
    common::assert_classes_identical_to_kotlinc_jdk(
        "ErasedLambdaParameterInlineCall",
        SOURCE,
        &["ErasedLambdaParameterInlineCallKt"],
    );
}
