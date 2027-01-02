//! Object literals of library bodies that delegate an interface, checked against the official
//! KLIB producer.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// A library body returns an object literal that delegates an interface to a value it holds.
#[test]
fn native_official_dependency_object_literal_delegates_an_interface_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyObjectLiteralDelegatesAnInterface.kt"
        ),
        "DependencyObjectLiteralDelegatesAnInterface",
    );
}
