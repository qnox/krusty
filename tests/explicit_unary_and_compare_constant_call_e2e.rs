//! Explicit calls of the builtin unary operators (`a.unaryMinus()`, `a.unaryPlus()`, `b.not()`)
//! and of `compareTo` (numeric, `Char` and `String`) are the same constants as their
//! operator spellings, so the checker evaluates them: annotation arguments and `const val` reads
//! built from them are compile-time constants, as in kotlinc.

use super::common;

const SOURCE: &str = include_str!("box_regressions/ExplicitUnaryAndCompareConstantCalls.kt");

#[test]
fn explicit_unary_and_compare_calls_are_checker_constants() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "ExplicitUnaryCompare"),
        "OK"
    );
    common::assert_classes_identical_to_kotlinc(
        "ExplicitUnaryCompare",
        SOURCE,
        &[
            "Ann",
            "Numeric",
            "Text",
            "Mixed",
            "Floating",
            "ExplicitUnaryCompareKt",
        ],
    );
}

/// A `compareTo` result is an ordinary `Int`, not an integer literal: it neither narrows to `Byte`
/// nor widens to `Long`.
#[test]
fn compare_to_results_are_not_integer_literals() {
    const REJECTED: &str = r#"
fun fooByte(p: Byte) = p
fun fooLong(p: Long) = p
fun test() {
    fooByte(5.compareTo(3))
    fooLong(5.compareTo(3))
    fooByte("a".compareTo("b"))
}
"#;
    let result = common::compiler_diagnostics(
        &[("CompareToLiteral.kt", REJECTED)],
        &[common::stdlib_jar()],
    );
    common::expect_identical_rejection(&result, "compare_to_results_are_not_integer_literals");
}
