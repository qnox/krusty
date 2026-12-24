//! Loop transfers (`break` / `continue`) leaving `try`/`finally` mark their line once before
//! finalizers, whereas rewritten inline returns (`return` / `return@label`) restore their line
//! after finalizers and result reloads at the physical jump, matching kotlinc.

use super::common;

const SOURCE: &str = include_str!("box_regressions/LoopTransferFinallyLines.kt");

#[test]
fn loop_transfer_finally_lines_match_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("LoopTransferFinallyLines.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn loop_transfer_finally_keeps_behavior() {
    common::expect_box_same_as_kotlinc(SOURCE, "LoopTransferFinallyLines");
}
