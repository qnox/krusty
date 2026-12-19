//! Scattered lookups into a long non-ASCII string stay cheap on Native: the string keeps a table of
//! checkpoints, so no lookup walks more than a bounded stretch of the text.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringRandomAccessLinear.kt");

#[test]
fn scattered_lookups_into_a_long_string_agree_with_kotlinc() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringRandomAccessLinear");
    expect_native_box(PROGRAM, "StringRandomAccessLinear", "OK");
}
