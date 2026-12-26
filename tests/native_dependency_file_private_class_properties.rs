//! A library body that reads a delegated property of a class private to its file, run against the
//! official Native producer. The complete portable Kotlin input stays in the shared multi-module
//! corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_reads_a_file_private_class_delegated_property() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyReadsAFilePrivateClassDelegatedProperty.kt"
        ),
        "DependencyBodyReadsAFilePrivateClassDelegatedProperty",
    );
}
