//! An explicit call of a builtin arithmetic operator (`a.plus(b)`) is the same constant as the
//! operator spelling (`a + b`): the checker evaluates it, so an annotation argument or a `const val`
//! read built from one is a compile-time constant, as in kotlinc.

use super::common;

const SOURCE: &str = include_str!("box_regressions/ExplicitArithmeticConstantCalls.kt");

#[test]
fn explicit_arithmetic_calls_are_checker_constants() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "ExplicitArithmetic"),
        "OK"
    );
    common::assert_classes_identical_to_kotlinc(
        "ExplicitArithmetic",
        SOURCE,
        &["Ann", "Direct", "ThroughConst", "ExplicitArithmeticKt"],
    );
}

/// An explicit arithmetic call is an `Int` value, not an integer literal: it widens to `Long` but
/// does not narrow to `Byte` or `Short`, unlike the operator `1 + 1`.
#[test]
fn explicit_arithmetic_calls_do_not_narrow_like_literals() {
    const REJECTED: &str = r#"
fun fooByte(p: Byte) = p
fun fooLong(p: Long) = p
const val DIV_ZERO: Long = 1.div(0)
fun test(x: Int) {
    fooByte(1.plus(1))
    fooLong(1.plus(1))
    fooLong(x.plus(1))
}
"#;
    let result = common::compiler_diagnostics(
        &[("ExplicitCallLiteral.kt", REJECTED)],
        &[common::stdlib_jar()],
    );
    common::expect_identical_rejection(&result, "explicit_arithmetic_calls_do_not_narrow");
}
