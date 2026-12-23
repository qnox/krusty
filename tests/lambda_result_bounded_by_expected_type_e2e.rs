use super::common;

/// The call's expected type bounds a result variable no argument has solved; it does not fix it.
/// The platform value a lambda returns is asserted once at the call result, as kotlinc emits it.
#[test]
fn an_expected_type_bounds_the_lambda_result_variable_it_does_not_fix_it() {
    let source = include_str!("box_regressions/lambdaResultBoundedByExpectedType.kt");
    common::expect_box_same_as_kotlinc(source, "lambda_result_bounded_by_expected_type");
}

/// The same holds for an extension call: the lambda's result is not cast to the expected type.
#[test]
fn an_expected_type_bounds_the_lambda_result_variable_of_an_extension_call() {
    let source = include_str!("box_regressions/lambdaResultBoundedByExpectedTypeOnExtension.kt");
    common::expect_box_same_as_kotlinc(source, "lambda_result_bounded_by_expected_type_extension");
}
