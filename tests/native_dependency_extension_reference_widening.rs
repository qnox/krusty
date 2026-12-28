//! A library body's reference to an extension of a supertype of the receiver it is used at,
//! run against the official Native producer. The complete portable Kotlin input stays in the
//! shared multi-module corpus.

use super::kotlin_box_native_conformance::{
    run_native_against_official_producer, run_native_against_official_producer_at_language_version,
};

#[test]
fn native_official_dependency_references_an_extension_of_a_supertype_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesAnExtensionOfASupertypeReceiver.kt"
        ),
        "DependencyReferencesAnExtensionOfASupertypeReceiver",
    );
}

// A library written at an older language version serializes the reference as a plain function
// reference, which the decoder upgrades with an invoke taking the receiver's own type.
#[test]
fn native_official_dependency_written_at_language_version_2_2_references_a_supertype_extension() {
    run_native_against_official_producer_at_language_version(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesAnExtensionOfASupertypeReceiver.kt"
        ),
        "DependencyReferencesAnExtensionOfASupertypeReceiverAt22",
        "2.2",
    );
}
