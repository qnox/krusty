use super::common;

/// `maxOf`, `minOf` and their `OrNull` forms refine by their lambda's result; an `Int` result
/// accepts neither the `Double` nor the `Float` form and falls to the generic one, with the
/// receiver written or implicit.
#[test]
fn an_int_lambda_result_falls_to_the_generic_overload_on_an_implicit_receiver() {
    let source = include_str!("box_regressions/lambdaResultRefinementFallsToGenericOverload.kt");
    common::expect_box_same_as_kotlinc(source, "lambda_result_refinement_generic_fallback");
}

/// The same fallback where the receiver names no type parameter (`IntArray`, `CharSequence`):
/// the unfitting `Double` and `Float` forms are dropped before specificity is ranked.
#[test]
fn an_int_lambda_result_falls_to_the_generic_overload_on_a_non_generic_receiver() {
    let source = include_str!("box_regressions/lambdaResultRefinementOnNonGenericReceiver.kt");
    common::expect_box_same_as_kotlinc(source, "lambda_result_refinement_non_generic_receiver");
}
