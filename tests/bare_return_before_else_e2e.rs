//! A bare `return` or `return@label` ends before an `else`, as in kotlinc, in statement and
//! expression position alike: the `else` belongs to the enclosing `if`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/bareReturnEndsBeforeElse.kt");

#[test]
fn a_bare_return_ends_before_else_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "BareReturnEndsBeforeElse");
}
