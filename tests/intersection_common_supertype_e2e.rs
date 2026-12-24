//! An intersection type erases to the common supertype of its components in a lambda parameter, a local and a SAM bridge, as kotlinc maps it, instead of to `Object`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/intersectionErasesToCommonSupertype.kt");

#[test]
fn an_intersection_carrier_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("IntersectionCarrier.kt", PROGRAM)]);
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
fn an_intersection_carrier_program_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "IntersectionCarrierKt");
}
