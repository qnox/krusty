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
