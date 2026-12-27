//! A function value converted to a Kotlin fun interface is wrapped in the file's `$sam$` class. The
//! reference compiler evaluates every operand but a plain read of a local into a local before it
//! constructs the wrapper, and a property reference is such a value, not a class of its own.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/samWrapperOfAnEvaluatedFunctionValue.kt");

#[test]
fn a_wrapped_function_value_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("SamWrapperOperand.kt", PROGRAM)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

#[test]
fn a_wrapped_function_value_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "SamWrapperOperandKt");
}
