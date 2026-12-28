//! A discarded `receiver.property++` still results in the old value, so kotlinc keeps it in a
//! temporary instead of swapping it under the receiver.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/discardedMemberPostfixKeepsOldValue.kt");

#[test]
fn the_discarded_postfix_program_matches_kotlin() {
    let classes = common::classes_against_kotlinc_module(&[(
        "discardedMemberPostfixKeepsOldValue.kt",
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
fn the_discarded_postfix_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "DiscardedMemberPostfixKeepsOldValue");
}
