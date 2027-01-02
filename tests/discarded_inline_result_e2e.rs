//! A discarded library inline call unboxes its scalar result, as kotlinc does.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/discardedLibraryInlineScalar.kt");
const STEM: &str = "DiscardedLibraryInlineScalar";

#[test]
fn discarded_library_inline_scalars_run() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn discarded_library_inline_scalars_match_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}
