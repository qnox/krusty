//! A library body's conversions of function values, run against the official Native producer.
//! The complete portable Kotlin input stays in the shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_body_converts_a_function_value_to_suspend_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyConvertsAFunctionValueToSuspend.kt"
        ),
        "DependencyBodyConvertsAFunctionValueToSuspend",
    );
}
