//! `String.replace(oldChar, newChar)` on Native is the stdlib's private `@GCUnsafeCall`
//! `Kotlin_String_replace`: the runtime replaces by UTF-16 unit, so a surrogate half goes and the
//! pair around it is cut, and a string holding no such unit comes back as itself.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringReplaceChar.kt");

#[test]
fn replacing_a_char_agrees_with_kotlinc() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringReplaceChar");
    expect_native_box(PROGRAM, "StringReplaceChar", "OK");
}
