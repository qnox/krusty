//! Bytecode parity against kotlinc for directly invoked lambdas and callable references.
//!
//! Direct-invoke expansions splice the callee in place without opening an inline lambda frame, so
//! the invocation block carries no start/source offset of its own, keeps the invocation's closing
//! line for an enclosing expression body's implicit return, and binds its parameters in forward
//! declaration order.

use super::common;

const SOURCE: &str = include_str!("box_regressions/directInvokeLineNumbersAndOrder.kt");

#[test]
fn direct_invoke_line_numbers_and_order_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("DirectInvokeLineNumbersAndOrder.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn direct_invoke_line_numbers_and_order_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("DirectInvokeLineNumbersAndOrder.kt", SOURCE)],
        "DirectInvokeLineNumbersAndOrder",
    );
}
