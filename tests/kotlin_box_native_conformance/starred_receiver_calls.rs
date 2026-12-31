//! Library calls over starred receivers, checked against the official KLIB producer.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// A library call of a function-typed result over a starred receiver.
#[test]
fn native_official_dependency_member_over_a_starred_receiver_runs() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCallsAMemberOverAStarredReceiver.kt"
        ),
        "DependencyCallsAMemberOverAStarredReceiver",
    );
}
