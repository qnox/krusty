//! A Native string holds its text in its own object: strings cut from, joined to and copied from
//! other strings keep their text through collections after those other strings are gone.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const PROGRAM: &str = include_str!("box_regressions/StringsKeepTheirOwnText.kt");

#[test]
fn strings_keep_their_own_text_through_collections_like_kotlinc() {
    assert_eq!(kotlinc_box_result(PROGRAM), "OK");
    expect_box_ok_with_stdlib(PROGRAM, "StringsKeepTheirOwnText");
    expect_native_box(PROGRAM, "StringsKeepTheirOwnText", "OK");
}

// PLATFORM-SPECIFIC: Kotlin promises no identity for equal string literals. Native emits one object
// per distinct literal, and the JVM interns them; wasm does not, so this is not a shared program.
const LITERAL_IDENTITY: &str = r#"
fun box(): String {
    val a = "literal text"
    val b = "literal text"
    return if (a === b) "OK" else "fail identity"
}
"#;

#[test]
fn a_literal_is_one_object_however_often_it_is_read() {
    assert_eq!(kotlinc_box_result(LITERAL_IDENTITY), "OK");
    expect_native_box(LITERAL_IDENTITY, "StringLiteralIdentity", "OK");
}
