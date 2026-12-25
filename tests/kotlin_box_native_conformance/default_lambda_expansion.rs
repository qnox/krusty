//! Default lambdas of inline functions that a library's bodies expand.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// Two library functions expand an inline function whose lambda parameter takes its default.
#[test]
fn native_official_dependency_expands_a_default_lambda_twice_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/DependencyBodyExpandsADefaultLambdaTwice.kt"),
        "DependencyBodyExpandsADefaultLambdaTwice",
    );
}
