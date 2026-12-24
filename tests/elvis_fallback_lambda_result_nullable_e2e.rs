use super::common;

/// The fallback of `cached ?: runIt { lookup() }` is the elvis call's second argument: its lambda
/// result variable may take the nullable `Info?`, and the elvis joins to `Info?` as kotlinc does.
#[test]
fn an_elvis_fallback_lambda_may_return_a_nullable_value() {
    let source = include_str!("box_regressions/elvisFallbackLambdaResultStaysNullable.kt");
    common::expect_box_same_as_kotlinc(source, "elvis_fallback_lambda_result_nullable");
}
