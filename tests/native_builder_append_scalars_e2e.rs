//! Boxed numbers and characters appended to a Native `StringBuilder` are rendered in place, with the
//! same text as the generic rendering.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringBuilderAppendsNumbersAndChars.kt");

#[test]
fn numbers_and_chars_appended_to_a_builder_read_as_their_rendering() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringBuilderAppendsNumbersAndChars");
    expect_native_box(PROGRAM, "StringBuilderAppendsNumbersAndChars", "OK");
}
