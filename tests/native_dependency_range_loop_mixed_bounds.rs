//! A library body that loops over a range whose bounds are an `Int` and a `Long`, run against the
//! official Native producer. The complete portable Kotlin input stays in the shared multi-module
//! corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_loops_over_a_range_of_mixed_signed_bounds_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/RangeLoopInLibraryBodyWithMixedSignedBounds.kt"),
        "RangeLoopInLibraryBodyWithMixedSignedBounds",
    );
}
