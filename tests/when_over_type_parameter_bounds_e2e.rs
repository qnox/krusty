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
