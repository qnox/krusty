//! A `when` over a value of a type parameter is checked against the parameter's bound, as kotlinc
//! checks it.

use super::common;

#[test]
fn when_over_bounded_type_parameters_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "WhenOverTypeParameterBounds",
        include_str!("box_regressions/whenOverTypeParameterBounds.kt"),
        &["WhenOverTypeParameterBoundsKt"],
    );
}

#[test]
fn a_missing_value_of_a_nullable_boolean_bound_is_reported() {
    const SRC: &str =
        "fun <T : Boolean?> missingNull(x: T): Int = when (x) { true -> 1; false -> 2 }\n\
fun <T : Boolean?> missingFalse(x: T): Int = when (x) { true -> 1; null -> 2 }\n";
    let jdk = common::jdk_modules();
    let diagnostics =
        common::front_end_diagnostics(SRC, &[common::stdlib_jar()], Some(jdk.as_path()));
    assert_eq!(
        diagnostics,
        [
            "'when' expression must be exhaustive. Add the 'null' branch or an 'else' branch.",
            "'when' expression must be exhaustive. Add the 'false' branch or an 'else' branch.",
        ]
    );
}

#[test]
fn a_missing_branch_over_several_bounds_names_the_first_bounds() {
    const SRC: &str = "sealed interface S\n\
object A : S\n\
object B : S\n\
sealed interface Q\n\
object X : Q, S\n\
object Y : Q\n\
interface M\n\
fun <T> sealedFirst(x: T): Int where T : S, T : Any = when (x) { A -> 1; is B -> 2 }\n\
fun <T> otherFirst(x: T): Int where T : Q, T : S = when (x) { X -> 1 }\n\
fun <T> openFirst(x: T): Int where T : M, T : S = when (x) { A -> 1 }\n\
fun <T> nullBoundFirst(x: T): Int where T : S?, T : M = when (x) { A -> 1; B -> 2; X -> 3 }\n";
    let jdk = common::jdk_modules();
    let diagnostics =
        common::front_end_diagnostics(SRC, &[common::stdlib_jar()], Some(jdk.as_path()));
    assert_eq!(
        diagnostics,
        [
            "'when' expression must be exhaustive. Add the 'X' branch or an 'else' branch.",
            "'when' expression must be exhaustive. Add the 'Y' branch or an 'else' branch.",
            "'when' expression must be exhaustive. Add an 'else' branch.",
            "'when' expression must be exhaustive. Add the 'null' branch or an 'else' branch.",
        ]
    );
}

#[test]
fn a_builtin_value_must_fit_every_bound() {
    const SRC: &str = "sealed interface S\n\
fun <T> a(x: T): Int where T : Any, T : S = when (x) { \"s\" -> 1; else -> 2 }\n\
fun <T> b(x: T): Int where T : S, T : Any = when (x) { \"s\" -> 1; else -> 2 }\n\
fun <T> c(x: T): Int where T : Number, T : Comparable<T> = when (x) { \"s\" -> 1; else -> 2 }\n\
fun <T> e(x: T): Int where T : CharSequence, T : Comparable<T> = when (x) { 1 -> 1; else -> 2 }\n";
    let jdk = common::jdk_modules();
    let diagnostics =
        common::front_end_diagnostics(SRC, &[common::stdlib_jar()], Some(jdk.as_path()));
    assert_eq!(
        diagnostics,
        [
            "when condition type 'String' is not comparable to subject 'T'",
            "when condition type 'String' is not comparable to subject 'T'",
            "when condition type 'String' is not comparable to subject 'T'",
            "when condition type 'Int' is not comparable to subject 'T'",
        ]
    );
}
