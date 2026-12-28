//! A library body that expands an inline function's default lambda more than once, run against the
//! official Native producer. The complete portable Kotlin input stays in the shared multi-module
//! corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_expands_a_default_lambda_twice_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyExpandsADefaultLambdaTwice.kt"),
        "DependencyBodyExpandsADefaultLambdaTwice",
    );
}
