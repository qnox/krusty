//! A safe call whose inlined lambda returns from the enclosing function keeps its receiver on the
//! stack (`dup; ifnull`), as kotlinc does.
//!
//! kotlinc's code generator follows a `return` with a `nop`, which defeats that fold, but its
//! inliner deletes the one in a copied lambda body with the other unreachable code. Where the
//! inline body tests the lambda's result (`takeIf`, `takeUnless`), the test stays behind the return
//! and the receiver keeps its temporary.

// PLATFORM: complete JVM class inventory and raw artifact comparison.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/safeCallLambdaNonLocalReturn.kt");

#[test]
fn the_returning_safe_call_program_matches_kotlin() {
    let classes =
        common::classes_against_kotlinc_module(&[("safeCallLambdaNonLocalReturn.kt", PROGRAM)]);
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
fn the_returning_safe_call_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "SafeCallLambdaNonLocalReturn");
}
