//! A lambda written in the block of `suspendCoroutine` or `suspendCoroutineUninterceptedOrReturn` is a class nested in the block's own, as kotlinc writes it, though the block runs in place.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/lambdaInSuspendCoroutineBlockIsAClass.kt");

#[test]
fn the_classes_are_the_reference_compilers() {
    let classes = common::classes_against_kotlinc_module(&[("BlockLambda.kt", PROGRAM)]);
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
    common::expect_box_ok_with_stdlib(PROGRAM, "BlockLambdaKt");
}
