//! Bytecode parity against kotlinc for directly invoked callable-reference operands.
//!
//! Only literal constants stay in place in the adapted call without taking a local (with their
//! placed read inheriting the call line), while evaluated arguments and mutable `var` reads bind to
//! unnamed temporaries before the adapted call.

use super::common;

const SOURCE: &str = include_str!("box_regressions/directInvokeRefOperands.kt");

#[test]
fn direct_invoke_ref_operands_match_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_module(&[("DirectInvokeRefOperands.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn direct_invoke_ref_operands_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("DirectInvokeRefOperands.kt", SOURCE)],
        "DirectInvokeRefOperands",
    );
}
