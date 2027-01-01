//! A `T : Comparable<T>` variable solved by the join of `Int` and `String` held its bound at the
//! join but not at each argument, so `1..""` and `h(1, "")` compiled. Star-projected arguments
//! still reach inferred variables as kotlinc captures them.

use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn a_comparable_bounded_variable_is_not_solved_by_a_join_of_unrelated_arguments() {
    let source = r#"fun <T : Comparable<T>> h(a: T, b: T): T = a
fun k(n: Int, s: String) {
    h(n, s)
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

#[test]
fn a_range_of_unrelated_operands_is_rejected() {
    let source = r#"fun f(n: Int, s: String, l: Long, c: Char, d: Double) {
    val a = n..s
    val b = n..<s
    val e = c..n
    val g = d..n
    val h = l..s
    val i = s..n
}
"#;
    let result = common::compiler_diagnostics_with_reference_args(&[("Main.kt", source)], &[], &[]);
    let observed = |output: &str| {
        errors(output)
            .iter()
            .map(|error| {
                (
                    error.file.clone(),
                    error.line,
                    error.column,
                    error.message.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let mismatch = |line, column, actual: &str, expected: &str| {
        (
            "Main.kt".to_string(),
            line,
            column,
            format!(
                "argument type mismatch: actual type is '{actual}', but '{expected}' was expected."
            ),
        )
    };
    assert_eq!(
        observed(&result.reference_stderr),
        [
            mismatch(2, 16, "String", "Int"),
            mismatch(3, 17, "String", "Int"),
            mismatch(4, 16, "Int", "Char"),
            mismatch(5, 16, "Int", "Double"),
            mismatch(6, 16, "String", "Int"),
            mismatch(7, 16, "Int", "String"),
        ],
        "kotlinc's complete diagnostics"
    );
    // krusty rejects every form, at the whole expression and with the builtin-operator wording;
    // kotlinc's ARGUMENT_TYPE_MISMATCH at the operand is the separate naming work.
    let operator = |line, operator: &str, left: &str, right: &str| {
        (
            "Main.kt".to_string(),
            line,
            13,
            format!("operator '{operator}' cannot be applied to '{left}' and '{right}'"),
        )
    };
    let mut krusty = observed(&result.krusty_stderr);
    krusty.extend(observed(&result.krusty_stdout));
    assert_eq!(
        krusty,
        [
            operator(2, "rangeTo", "Int", "String"),
            operator(3, "rangeUntil", "Int", "String"),
            operator(4, "rangeTo", "Char", "Int"),
            operator(5, "rangeTo", "Double", "Int"),
            operator(6, "rangeTo", "Long", "String"),
            operator(7, "rangeTo", "String", "Int"),
        ]
    );
}

#[test]
fn a_star_argument_is_captured_by_an_inferred_type_variable() {
    let source = include_str!("box_regressions/StarProjectedArgumentCapturedByInferredVariable.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}

#[test]
fn an_integer_literal_takes_the_type_of_the_bounded_solution() {
    let source = include_str!("box_regressions/IntegerLiteralTakesTheTypeOfTheBoundedSolution.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
