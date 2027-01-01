//! A local generic function is inferred and bound-checked like a top-level one: its variable is
//! not solved by the join of unrelated arguments, and an integer literal takes the solved type.

use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn a_local_comparable_bounded_function_rejects_unrelated_arguments() {
    let source = r#"fun k(n: Int, s: String) {
    fun <T : Comparable<T>> h(a: T, b: T): T = a
    h(n, s)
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
    // kotlinc reports the mismatched argument; krusty's wording for a failed local call is the
    // separate naming work, but it must reject the call.
    assert_eq!(
        observed(&result.reference_stderr),
        [(
            "Main.kt".to_string(),
            3,
            10,
            "argument type mismatch: actual type is 'String', but 'Int' was expected.".to_string()
        )]
    );
    assert_eq!(
        observed(&result.krusty_stderr),
        [(
            "Main.kt".to_string(),
            3,
            5,
            "none of the following candidates is applicable:".to_string()
        )]
    );
}

#[test]
fn a_local_bounded_function_takes_the_type_of_the_solution_for_a_literal() {
    let source = include_str!("box_regressions/LocalBoundedFunctionTakesTheLiteralType.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
