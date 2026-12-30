//! A function reference converted to a fun interface through a contravariantly projected slot is one class that implements the interface and `FunctionAdapter`, as kotlinc writes it.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/projectedFunInterfaceFusedWithReference.kt");

#[test]
fn a_fused_projected_reference_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("ProjectedFused.kt", PROGRAM)]);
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
fn a_fused_projected_reference_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "ProjectedFusedKt");
}
