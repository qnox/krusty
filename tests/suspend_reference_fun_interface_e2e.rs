//! A reference converted to a suspend fun interface is one class that implements the interface and `FunctionAdapter`, as kotlinc writes it: its suspend method calls the function itself, whether the function suspends or an ordinary one is adapted to a suspend method.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/suspendReferenceFusedWithFunInterface.kt");

#[test]
fn a_fused_suspend_reference_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("SuspendFused.kt", PROGRAM)]);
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
fn a_fused_suspend_reference_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "SuspendFusedKt");
}
