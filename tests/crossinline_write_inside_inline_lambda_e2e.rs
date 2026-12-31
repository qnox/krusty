//! A crossinline lambda handed to the standard library's inline `Continuation` writes a local
//! that an enclosing inline lambda also sees: the write reaches the local the function reads.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const PROGRAM: &str = include_str!("box_regressions/CrossinlineWriteInsideInlineLambda.kt");

#[test]
fn a_crossinline_lambda_writes_a_local_seen_by_an_enclosing_inline_lambda_on_the_jvm() {
    expect_box_ok_with_stdlib(PROGRAM, "CrossinlineWriteInsideInlineLambda");
}

#[test]
fn a_crossinline_lambda_writes_a_local_seen_by_an_enclosing_inline_lambda_on_native() {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    expect_box_ok_with_stdlib(PROGRAM, "CrossinlineWriteInsideInlineLambda");
    expect_native_box(PROGRAM, "CrossinlineWriteInsideInlineLambda", "OK");
}
