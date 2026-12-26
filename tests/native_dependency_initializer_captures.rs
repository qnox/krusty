//! A library class initializer's closure captures, run against the official Native producer. The
//! complete portable Kotlin input stays in the shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_initializer_captures_a_mutable_local_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyInitializerCapturesAMutableLocal.kt"),
        "DependencyInitializerCapturesAMutableLocal",
    );
}
