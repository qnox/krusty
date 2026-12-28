//! A library body's read of a property its final class inherits, run against the official Native
//! producer. The complete portable Kotlin input stays in the shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_reads_an_inherited_stable_property_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReadsAnInheritedStableProperty.kt"),
        "DependencyReadsAnInheritedStableProperty",
    );
}
