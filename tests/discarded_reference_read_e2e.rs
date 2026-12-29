//! A discarded assertion, cast or array read leaves its reference boxed, as kotlinc does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/discardedScalarReadOfAReference.kt");
const STEM: &str = "DiscardedScalarReadOfAReference";

#[test]
fn discarded_scalar_reads_run() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn discarded_scalar_reads_match_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
