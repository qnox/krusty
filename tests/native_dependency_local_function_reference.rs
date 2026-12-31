//! A library body's reference to a local function, run against the official Native producer. The
//! complete portable Kotlin input stays in the shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_references_a_local_function_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReferencesALocalFunction.kt"),
        "DependencyReferencesALocalFunction",
    );
}
