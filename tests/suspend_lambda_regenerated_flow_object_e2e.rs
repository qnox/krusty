//! A suspend lambda converted to a suspend fun interface, or inlined into an object that an inline function regenerates, is the class kotlinc writes: the continuation takes the interface method's name, the receiver is captured and named as an inlined lambda's, and the result marker of an inlined lambda is kept or dropped by where the call is written.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/suspendLambdaInlinedIntoRegeneratedFlowObject.kt");

#[test]
fn the_classes_are_the_reference_compilers() {
    let classes = common::classes_against_kotlinc_module(&[("FlowObject.kt", PROGRAM)]);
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
    common::expect_box_ok_with_stdlib(PROGRAM, "FlowObjectKt");
}
