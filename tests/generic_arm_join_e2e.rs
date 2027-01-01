//! Arms joined as `Any` do not cast a generic call's result, as in kotlinc.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/genericArmsJoinedAsAny.kt");
const STEM: &str = "GenericArmsJoinedAsAny";

#[test]
fn generic_arms_joined_as_any_run() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn generic_arms_joined_as_any_match_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
