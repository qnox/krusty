use super::common;

/// A function-typed parameter whose result is an open variable takes a postponed producer's
/// result as one more lower bound: `both("s", 1, { x: String -> x }, identityFunction())` joins the
/// lambda's `String` with the producer's `Int` as kotlinc does, instead of keeping the first.
#[test]
fn a_function_result_variable_joins_the_results_of_postponed_function_producers() {
    let source = include_str!("box_regressions/functionResultJoinsFunctionProducers.kt");
    common::expect_box_same_as_kotlinc(source, "function_result_joins_function_producers");
}
