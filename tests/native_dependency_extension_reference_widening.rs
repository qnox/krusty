//! A library body's reference to an extension of a supertype of the receiver it is used at,
//! run against the official Native producer. The complete portable Kotlin input stays in the
//! shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_references_an_extension_of_a_supertype_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesAnExtensionOfASupertypeReceiver.kt"
        ),
        "DependencyReferencesAnExtensionOfASupertypeReceiver",
    );
}
