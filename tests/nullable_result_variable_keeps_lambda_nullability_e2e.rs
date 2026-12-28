use super::common;

/// A generic result `X?` expected as `A?` bounds `X` by `A?` from above, so a lambda that returns
/// `A?` is the variable's evidence rather than being rejected against `X = A`.
#[test]
fn a_nullable_result_variable_accepts_a_lambda_returning_a_nullable_value() {
    let source = include_str!("box_regressions/nullableResultVariableKeepsLambdaNullability.kt");
    common::expect_box_same_as_kotlinc(source, "nullable_result_variable_keeps_lambda_nullability");
}
