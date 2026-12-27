//! An array constructor is an inline function of the standard library: the operands a caller already pushed are saved around its loop and restored after it, as kotlinc's inliner does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/arrayConstructorBesideOperands.kt");

#[test]
fn an_array_constructor_beside_pending_operands_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("ArrayOperands.kt", PROGRAM)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn an_array_constructor_beside_pending_operands_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "ArrayOperandsKt");
}
