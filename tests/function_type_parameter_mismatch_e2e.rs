//! A function type of one arity is related to another by its parameters (contravariant) and its
//! result (covariant), not by arity alone: `(Int) -> Int?` is not a `(String) -> String?`.

use super::common;

const MISMATCHED: &str = r#"
fun nullable(q: (Int) -> Int?): Any {
    val bad: (String) -> String? = q
    return bad
}

fun plain(q: (Int) -> Int): Any {
    val bad: (String) -> String = q
    return bad
}

fun result(q: (Int) -> Int): Any {
    val bad: (Int) -> String = q
    return bad
}

fun parameter(q: (Int) -> Int): Any {
    val bad: (String) -> Int = q
    return bad
}
"#;

#[test]
fn a_function_value_of_other_parameter_or_result_types_is_rejected_like_kotlinc() {
    let sources = [("Main.kt", MISMATCHED)];
    let reference_args = common::language_directives::kotlinc_args(MISMATCHED);
    common::assert_errors_match_kotlinc(&sources, &reference_args);
}

const ACCEPTED: &str = r#"
fun widerParameter(q: (Any) -> Int): (String) -> Int = q
fun narrowerResult(q: (Int) -> String): (Int) -> CharSequence = q
fun nullableResult(q: (Int) -> String): (Int) -> String? = q
fun starParameter(q: (Int) -> String): (Nothing) -> Any? = q

fun box(): String {
    if (widerParameter { it.hashCode() }("a") != "a".hashCode()) return "wider"
    if (narrowerResult { "r" }(1) != "r") return "narrower"
    if (nullableResult { "n" }(1) != "n") return "nullable"
    return "OK"
}
"#;

#[test]
fn a_function_value_that_fits_by_variance_is_accepted() {
    common::assert_accepted_like_kotlinc(ACCEPTED);
    assert_eq!(
        common::expect_box_run_with_stdlib(ACCEPTED, "FunctionTypeParameterMismatch"),
        "OK"
    );
}
