//! A discarded `try` unboxes a generic call's result at the type of the `try`, as kotlinc does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/discardedTryOfGenericPrimitive.kt");
const STEM: &str = "DiscardedTryOfGenericPrimitive";

#[test]
fn discarded_try_of_a_generic_primitive_runs() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn discarded_try_of_a_generic_primitive_matches_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
