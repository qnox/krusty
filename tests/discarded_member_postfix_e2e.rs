//! A discarded `receiver.property++` still results in the old value, so kotlinc keeps it in a
//! temporary instead of swapping it under the receiver.
// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/discardedMemberPostfixKeepsOldValue.kt");

const JVM_FIELD: &str = include_str!("box_regressions/discardedJvmFieldPostfixKeepsOldValue.kt");

fn assert_the_complete_classes_match(file: &str, program: &str) {
    let classes = common::classes_against_kotlinc_module(&[(file, program)]);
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
fn the_discarded_postfix_program_matches_kotlin() {
    assert_the_complete_classes_match("discardedMemberPostfixKeepsOldValue.kt", PROGRAM);
}

#[test]
fn the_discarded_jvm_field_postfix_program_matches_kotlin() {
    assert_the_complete_classes_match("discardedJvmFieldPostfixKeepsOldValue.kt", JVM_FIELD);
}

#[test]
fn the_discarded_postfix_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "DiscardedMemberPostfixKeepsOldValue");
}

#[test]
fn the_discarded_jvm_field_postfix_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(JVM_FIELD, "DiscardedJvmFieldPostfixKeepsOldValue");
}
