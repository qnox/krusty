//! A crossinline lambda that takes a parameter and captures a local is lifted into the anonymous
//! object's own captures, and the superclass constructor argument still reads its own parameter.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const PROGRAM: &str =
    include_str!("box_regressions/CrossinlineCapturingLambdaKeepsSuperArgument.kt");

#[test]
fn a_lifted_capturing_lambda_keeps_the_superclass_constructor_argument_on_the_jvm() {
    expect_box_ok_with_stdlib(PROGRAM, "CrossinlineCapturingLambdaKeepsSuperArgument");
}

#[test]
fn a_lifted_capturing_lambda_keeps_the_superclass_constructor_argument_on_native() {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    expect_box_ok_with_stdlib(PROGRAM, "CrossinlineCapturingLambdaKeepsSuperArgument");
    expect_native_box(
        PROGRAM,
        "CrossinlineCapturingLambdaKeepsSuperArgument",
        "OK",
    );
}
