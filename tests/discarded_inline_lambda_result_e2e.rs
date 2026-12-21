//! A statement-position inline call whose lambda ends in a value discards that value after the
//! call, not inside the lambda.
//!
//! kotlinc leaves the inlined lambda's result on the operand stack through the end of the lambda's
//! locals and the call line it returns to (`markLineNumberAfterInlineIfNeeded`); the statement's
//! `pop` follows there. That `pop` is the call line's instruction, so the frame's closing `nop` is
//! redundant and the cleanup drops it. Popping inside the lambda left the `pop` on the lambda's line
//! and made the closing `nop` the call line's only instruction: one byte longer, with the lambda's
//! locals one byte wider.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aDiscardedInlineLambdaResultRuns.kt");

#[test]
fn a_discarded_inline_lambda_result_pops_on_the_call_line_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "Lambdas.kt",
        &common::portable_sources::program_file(SOURCE, "Lambdas.kt"),
    )]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
