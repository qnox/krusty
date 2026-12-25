//! A generic call's erased result is narrowed where the enclosing expression consumes it, after
//! the locals of the block the call ends have gone out of scope, so their debug ranges stop in
//! front of the `checkcast` kotlinc emits there.
use super::common;

const SOURCE: &str = include_str!("box_regressions/BlockLocalsEndBeforeCallResultCast.kt");

#[test]
fn block_locals_end_before_the_cast_of_a_trailing_generic_call() {
    common::assert_class_code_matches_kotlinc(
        "BlockLocalsEndBeforeCallResultCast",
        SOURCE,
        "BlockLocalsEndBeforeCallResultCastKt",
    );
}
