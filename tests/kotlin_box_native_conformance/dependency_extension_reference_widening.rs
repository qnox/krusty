//! A library body's reference to an extension of a supertype of the receiver it is used at,
//! run against the official Native producer. The complete portable Kotlin input stays in the
//! shared multi-module corpus.

use super::super::box_reference_classes;
use super::{compile_native_against_official_producer, run_native_against_official_producer};

/// The same, with each library written at `version`, as a library published by an older compiler
/// is: its serialized IR keeps the forms that compiler wrote.
fn run_native_against_official_producer_at_language_version(
    source: &str,
    stem: &str,
    version: &str,
) {
    box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole producer and consumer");
    compile_native_against_official_producer(
        source,
        stem,
        &["-language-version", version, "-api-version", version],
    );
}

#[test]
fn native_official_dependency_references_an_extension_of_a_supertype_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyReferencesAnExtensionOfASupertypeReceiver.kt"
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
            "../box_regressions/multimodule/DependencyReferencesAnExtensionOfASupertypeReceiver.kt"
        ),
        "DependencyReferencesAnExtensionOfASupertypeReceiverAt22",
        "2.2",
    );
}
