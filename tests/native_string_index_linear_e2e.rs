//! String operations that take or return a UTF-16 index cost the text they cover on Native, where
//! strings are UTF-8: `split`, `indexOf` from a start and `substring` over a long text finish
//! within the test deadline instead of re-walking the prefix for each part.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringIndexSearchLinear.kt");

#[test]
fn indexed_string_operations_are_linear_and_agree_with_kotlinc() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringIndexSearchLinear");
    expect_native_box(PROGRAM, "StringIndexSearchLinear", "OK");
}
