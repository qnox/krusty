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
