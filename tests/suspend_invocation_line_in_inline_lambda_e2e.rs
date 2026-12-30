//! An invocation of a suspend function value that an inlined lambda captured marks its own line
//! again where the coroutine resumes, as kotlinc does.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/suspendInvocationInInlineLambdaMarksItsLine.kt");

#[test]
fn every_class_of_the_program_matches_kotlin() {
    let classes = common::classes_against_kotlinc_module(&[(
        "suspendInvocationInInlineLambdaMarksItsLine.kt",
        PROGRAM,
    )]);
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
fn the_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "SuspendInvocationInInlineLambdaMarksItsLine");
}
