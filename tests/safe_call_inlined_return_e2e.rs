//! A safe call whose inlined lambda returns from the enclosing function keeps its receiver on the
//! stack (`dup; ifnull`), as kotlinc does.
//!
//! kotlinc's code generator follows a `return` with a `nop`, which defeats that fold, but its
//! inliner deletes the one in a copied lambda body with the other unreachable code. Where the
//! inline body tests the lambda's result (`takeIf`, `takeUnless`), the test stays behind the return
//! and the receiver keeps its temporary.

use super::common;
use super::common::{compare_with_kotlinc_plugin, method_instructions};

const PROGRAM: &str = include_str!("box_regressions/safeCallLambdaNonLocalReturn.kt");

#[test]
fn a_returning_lambda_leaves_the_safe_call_receiver_on_the_stack() {
    let Some(built) = compare_with_kotlinc_plugin(
        "safeCallLambdaNonLocalReturn",
        PROGRAM,
        "SafeCallLambdaNonLocalReturnKt",
        &[common::stdlib_jar(), common::jdk_modules()],
        "25",
        &[],
    ) else {
        eprintln!("skipping: reference kotlinc or javap unavailable");
        return;
    };
    for member in [
        "String letReturn(",
        "String runReturn(",
        "void letReturnUnit(",
        "int takeIfReturn(",
        "int takeUnlessReturn(",
        "int takeIfResult(",
    ] {
        let reference = method_instructions(&built.reference, member);
        assert!(!reference.is_empty(), "{member} not found");
        assert_eq!(
            method_instructions(&built.krusty, member),
            reference,
            "{member}"
        );
    }
}

#[test]
fn the_returning_safe_call_program_runs_like_kotlin() {
    common::expect_box_same_as_kotlinc(PROGRAM, "SafeCallLambdaNonLocalReturn");
}
