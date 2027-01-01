//! A `return` with no value may be followed by the `else` of its `if` or a `when` entry's arrow:
//! the value is present only when the next token can start an expression, as kotlinc's `parseReturn`.

use super::common;

#[test]
fn a_return_before_else_has_no_value() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/BareJumpBeforeElse.kt"),
        "BareJumpBeforeElse",
    );
}
