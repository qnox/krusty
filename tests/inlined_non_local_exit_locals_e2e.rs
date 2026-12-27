//! A non-local exit of a lambda inlined into a `try` runs the `finally` in the middle of the
//! inlined code, and kotlinc takes that copy out of the inlined locals' ranges.

use super::common;

const RETURN: &str =
    include_str!("box_regressions/inlinedNonLocalReturnSplitsLocalsAroundFinally.kt");

/// The same for a `break` and a `continue` of the caller's loop.
const JUMPS: &str =
    include_str!("box_regressions/inlinedNonLocalJumpSplitsLocalsAroundFinally.kt");

/// A return that runs two `finally` blocks: the locals resume once, behind the last copy.
const TWO_FINALLY: &str =
    include_str!("box_regressions/inlinedNonLocalReturnPastTwoFinallyBlocks.kt");
#[test]
fn locals_split_around_the_finally_of_a_non_local_return_like_kotlinc() {
    let source =
        krusty::conformance::prepare_test_source(RETURN, krusty::conformance::TestTarget::Jvm);
    common::assert_classes_identical_to_kotlinc(
        "InlinedNonLocalReturnSplitsLocalsAroundFinally",
        &source,
        &["InlinedNonLocalReturnSplitsLocalsAroundFinallyKt"],
    );
}

/// The `LocalVariableTable` of every method, in class order.
fn local_tables(javap: &str) -> Vec<Vec<String>> {
    let mut tables: Vec<Vec<String>> = Vec::new();
    let mut inside = false;
    for line in javap.lines().map(str::trim) {
        if line == "LocalVariableTable:" {
            tables.push(Vec::new());
            inside = true;
        } else if inside && line.starts_with(|first: char| first.is_ascii_digit() || first == 'S') {
            tables
                .last_mut()
                .expect("an open table")
                .push(line.to_string());
        } else {
            inside = false;
        }
    }
    tables
}

#[test]
fn locals_split_around_the_finally_of_a_non_local_jump_like_kotlinc() {
    let comparison = common::compare_with_kotlinc_plugin(
        "InlinedNonLocalJumpLocals",
        JUMPS,
        "InlinedNonLocalJumpLocalsKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are provisioned");
    let kotlinc = local_tables(&comparison.reference);
    assert!(!kotlinc.is_empty(), "kotlinc writes local tables");
    assert_eq!(local_tables(&comparison.krusty), kotlinc);
    common::expect_box_same_as_kotlinc(JUMPS, "inlined_non_local_jump_locals");
}

#[test]
fn locals_resume_behind_the_last_of_two_finally_copies_like_kotlinc() {
    let comparison = common::compare_with_kotlinc_plugin(
        "InlinedNonLocalReturnTwoFinally",
        TWO_FINALLY,
        "InlinedNonLocalReturnTwoFinallyKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are provisioned");
    let kotlinc = local_tables(&comparison.reference);
    assert!(!kotlinc.is_empty(), "kotlinc writes local tables");
    assert_eq!(local_tables(&comparison.krusty), kotlinc);
    common::expect_box_same_as_kotlinc(TWO_FINALLY, "inlined_non_local_return_two_finally");
}
