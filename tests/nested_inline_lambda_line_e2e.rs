//! An inlined lambda whose result is another inline call returns on that result's line again.
//!
//! kotlinc marks a lambda's implicit `return` at the end of its trailing expression once the value
//! is on the stack, and the inliner leaves a `nop` where the `return` was. After an inline call
//! kotlinc has forgotten the line in effect (`markLineNumberAfterInlineIfNeeded`), so for
//! `run { run { one() } }` that mark is written again and the `nop` is its line's only instruction:
//! the cleanup keeps it, inside the outer lambda's locals. The lambda body's `}` is not that line;
//! a trailing expression that spans lines returns on its last one.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aLambdaReturningAnInlineCallRuns.kt");

#[test]
fn a_lambda_returning_an_inline_call_marks_its_return_line_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "Nested.kt",
        &common::program_file(SOURCE, "Nested.kt"),
    )]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
