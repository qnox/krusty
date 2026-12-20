use super::common;

/// A do-while is left only when its condition is false, so the variable the condition tested
/// against `null` is non-null after the loop, as after a `while`. A `break` leaves before the
/// condition is read and publishes nothing.
#[test]
fn a_do_while_exit_narrows_the_operand_its_condition_tested() {
    let source = include_str!("box_regressions/doWhileExitNarrowsConditionOperand.kt");
    common::expect_box_same_as_kotlinc(source, "do_while_exit_narrows_condition_operand");
}

/// A `break` inside the condition can leave before the null test ran, so nothing is narrowed:
/// kotlinc rejects the dereference and so must krusty, with the same diagnostic.
#[test]
fn a_break_inside_the_condition_publishes_no_exit_narrowing() {
    let result = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "fun f(x: String?, stop: Boolean): Int {\n\
             \x20   do {} while ((if (stop) break else false) || x == null)\n\
             \x20   return x.length\n\
             }\n",
        )],
        &[common::stdlib_jar()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 1);
    common::expect_identical_rejection(&result, "break inside a do-while condition");
}
