//! A library suspend function whose body is an inline call with a lambda that suspends and returns
//! from the function, run against the official Native producer.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_suspends_in_an_inline_lambda_that_returns() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodySuspendsInAnInlineLambdaThatReturns.kt"
        ),
        "DependencyBodySuspendsInAnInlineLambdaThatReturns",
    );
}
