//! A function value converted to a suspend function type and passed to an inline parameter is
//! placed as the inline function's lambda, as kotlinc places it, with no class for the conversion.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/suspendConversionOfFunctionValueOnInlineArgument.kt");

#[test]
fn the_classes_are_the_reference_compilers() {
    let classes = common::classes_against_kotlinc_module(&[("ConvertedArgument.kt", PROGRAM)]);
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
fn the_program_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "ConvertedArgumentKt");
}
