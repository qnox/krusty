//! A `return@label` without a value makes a lambda with an open result return `Unit`: its last
//! value is discarded on every path.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/valuelessLabelledReturnFromInlinedLambda.kt");
const STEM: &str = "ValuelessLabelledReturnFromInlinedLambda";

#[test]
fn valueless_labelled_return_makes_the_lambda_unit() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn valueless_labelled_return_matches_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}

#[test]
fn an_open_last_value_joins_the_valueless_exits_like_kotlinc() {
    let program = include_str!("box_regressions/valuelessLabelledReturnJoinedResult.kt");
    let stem = "ValuelessLabelledReturnJoinedResult";
    assert_eq!(common::expect_box_run_with_stdlib(program, stem), "OK");
    for class in [format!("{stem}Kt"), "Held".to_string(), "Token".to_string()] {
        common::byte_diff_against_kotlinc_cp(stem, program, &class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

/// The last value beside a valueless `return@label` is a `try` or `when` whose branches are still
/// open, so the lambda is `Any`.
#[test]
fn open_branches_join_the_valueless_exits_in_the_signature() {
    let program = include_str!("box_regressions/valuelessLabelledReturnJoinedBranches.kt");
    let stem = "ValuelessLabelledReturnJoinedBranches";
    let class = format!("{stem}Kt");
    assert_eq!(common::expect_box_run_with_stdlib(program, stem), "OK");
    common::byte_diff_against_kotlinc_cp(stem, program, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
