//! A `StringBuilder` keeps its UTF-16 length and its walk position while it grows, so reading
//! `length` and `get` between appends stays linear on Native, and stays right after the text is
//! cut, reversed or cleared.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringBuilderIndexLinear.kt");

#[test]
fn builder_length_and_indexing_agree_with_kotlinc_while_it_grows() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringBuilderIndexLinear");
    expect_native_box(PROGRAM, "StringBuilderIndexLinear", "OK");
}
