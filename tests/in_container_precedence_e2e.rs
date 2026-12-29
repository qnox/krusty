//! The container of `in` / `!in` is an elvis-level expression, so `x in 10 downTo 1 step 2` is a
//! membership test of the stepped progression, in an expression and in a `when` condition.

use super::common;

#[test]
fn an_infix_call_or_elvis_applies_to_the_container_of_in() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/InContainerInfixPrecedence.kt"),
        "InContainerInfixPrecedence",
    );
}
