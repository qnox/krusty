use super::common;

/// A do-while is left only when its condition is false, so the variable the condition tested
/// against `null` is non-null after the loop, as after a `while`. A `break` leaves before the
/// condition is read and publishes nothing.
#[test]
fn a_do_while_exit_narrows_the_operand_its_condition_tested() {
    let source = include_str!("box_regressions/doWhileExitNarrowsConditionOperand.kt");
    common::expect_box_same_as_kotlinc(source, "do_while_exit_narrows_condition_operand");
}
