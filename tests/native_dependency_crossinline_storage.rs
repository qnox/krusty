//! A library inlining another library's inline member whose crossinline lambda is stored by a
//! created lambda must keep the crossinline lambda as a value rather than expanding it inline.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_inlines_a_crossinline_lambda_stored_by_another_library() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/CrossinlineLambdaStoredByAnotherLibraryInline.kt"
        ),
        "CrossinlineLambdaStoredByAnotherLibraryInline",
    );
}

#[test]
fn native_official_dependency_inlines_a_crossinline_lambda_stored_by_another_library_directly() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/CrossinlineLambdaStoredByAnotherLibraryInlineDirect.kt"
        ),
        "CrossinlineLambdaStoredByAnotherLibraryInlineDirect",
    );
}
