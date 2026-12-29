//! A star argument of a contravariant parameter is `in Nothing`: `Comparable<*>` is no
//! `Comparable<String>`. Treating it as assignable let a `T : Comparable<T>` variable be solved by
//! the join of `Int` and `String`, so `1..""` and `max(1, "")` compiled.

use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn a_star_comparable_is_not_a_comparable_of_a_written_argument() {
    let source = r#"fun f(c: Comparable<*>, k: Comparable<Int>) {
    val a: Comparable<String> = c
    val b: Comparable<Comparable<*>> = c
    val d: Comparable<Nothing> = c
    val e: Comparable<*> = k
}
"#;
    common::assert_errors_match_kotlinc(&[("Main.kt", source)], &[]);
}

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
    assert_ne!(result.reference_code, 0, "kotlinc rejects the program");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    // The wording is the builtin-operator one; kotlinc reports ARGUMENT_TYPE_MISMATCH at the
    // operand, which is the separate naming work.
    assert_eq!(
        krusty
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (2, 13, "operator 'rangeTo' cannot be applied to 'Int' and 'String'"),
            (3, 13, "operator 'rangeUntil' cannot be applied to 'Int' and 'String'"),
            (4, 13, "operator 'rangeTo' cannot be applied to 'Char' and 'Int'"),
            (5, 13, "operator 'rangeTo' cannot be applied to 'Double' and 'Int'"),
            (6, 13, "operator 'rangeTo' cannot be applied to 'Long' and 'String'"),
            (7, 13, "operator 'rangeTo' cannot be applied to 'String' and 'Int'"),
        ]
    );
}
