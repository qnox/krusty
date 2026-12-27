//! `runCatching` around a suspension point is expanded from library bytecode too, and keeps the
//! state machine's slots where kotlinc has them.
use super::common;

const SOURCE: &str = include_str!("box_regressions/RunCatchingSuspendBytes.kt");

#[test]
fn suspending_run_catching_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc("RunCatchingSuspendBytes", SOURCE, "Runner");
}
