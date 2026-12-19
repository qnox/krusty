//! Differential bytecode parity for line numbers after `suspendCoroutineUninterceptedOrReturn`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/uninterceptedSuspensionLines.kt");

#[test]
fn unintercepted_suspension_lines_match_kotlinc_bytecode() {
    let classes =
        common::classes_against_kotlinc_module(&[("UninterceptedSuspensionLines.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn unintercepted_suspension_lines_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("UninterceptedSuspensionLines.kt", SOURCE)],
        "UninterceptedSuspensionLinesKt",
    );
}
