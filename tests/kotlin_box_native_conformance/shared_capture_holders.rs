//! Field-backed shared captures that an official Kotlin/Native KLIB's inline bodies splice.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: link the canonical portable consumers to an official Kotlin/Native KLIB.
#[test]
fn native_official_dependency_resumes_field_backed_shared_captures() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/dependencyKlibClosureSuspendSharedField.kt"),
        "dependencySuspendInlineFieldBackedSharedCapture",
    );
}

#[test]
fn native_official_dependency_splices_field_backed_shared_captures() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/dependencyKlibClosureSharedField.kt"),
        "dependencyInlineFieldBackedSharedCapture",
    );
}
