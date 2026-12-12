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

/// A `compareTo` result (including inside compound expressions) is an ordinary `Int`, not an
/// integer literal: it neither narrows to `Byte` nor widens to `Long`. Explicit `unaryPlus()` and
/// `unaryMinus()` calls widen to `Long` like `plus()`, but never narrow to `Byte`.
#[test]
fn compare_to_and_explicit_unary_results_are_not_integer_literals() {
    const REJECTED: &str = r#"
fun fooByte(p: Byte) = p
fun fooLong(p: Long) = p
fun test() {
    fooByte(5.compareTo(3))
    fooLong(5.compareTo(3))
    fooByte("a".compareTo("b"))
    fooByte(5.compareTo(3) + 1)
    fooLong(5.compareTo(3) + 1)
    fooByte(-5.compareTo(3))
    fooLong(-5.compareTo(3))
    fooByte("a".compareTo("b") + 1)
    fooLong("a".compareTo("b") + 1)
    fooByte(5.compareTo(3).plus(1))
    fooLong(5.compareTo(3).plus(1))
    fooByte(5.compareTo(3).unaryMinus())
    fooLong(5.compareTo(3).unaryMinus())
    fooByte(1.plus(5.compareTo(3)))
    fooLong(1.plus(5.compareTo(3)))
    fooByte(1.unaryMinus())
    fooLong(1.unaryMinus())
    fooByte(1.unaryPlus())
    fooLong(1.unaryPlus())
    fooByte(1.unaryMinus() + 1)
    fooLong(1.unaryMinus() + 1)
    fooByte(1.plus(1).unaryMinus())
    fooLong(1.plus(1).unaryMinus())
}
"#;
    let result = common::compiler_diagnostics(
        &[("CompareToLiteral.kt", REJECTED)],
        &[common::stdlib_jar()],
    );
    common::expect_identical_rejection(
        &result,
        "compare_to_and_explicit_unary_results_are_not_integer_literals",
    );
}
