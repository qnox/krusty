//! A library body's bound reference whose result names the declaration's own formals, run against
//! the official Native producer. The complete portable Kotlin input stays in the shared
//! multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_references_a_member_of_a_generic_interface_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesAMemberOfAGenericInterface.kt"
        ),
        "DependencyReferencesAMemberOfAGenericInterface",
    );
}
