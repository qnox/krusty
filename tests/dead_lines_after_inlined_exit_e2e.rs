//! An inlined lambda that leaves by `return`, `break` or `throw` is followed by kotlinc's
//! unreachable line numbers, and the last of them survives dead code removal.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/deadLinesAfterInlinedExit.kt");

#[test]
fn the_inlined_exit_program_matches_kotlin() {
    let classes =
        common::classes_against_kotlinc_module(&[("deadLinesAfterInlinedExit.kt", PROGRAM)]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "complete class inventory"
    );
    let differences = classes
        .reference
        .iter()
        .filter_map(|(name, reference)| {
            let ours = &classes.krusty[name];
            (reference != ours).then(|| common::exact_class_difference(name, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn the_inlined_exit_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "DeadLinesAfterInlinedExit");
}
