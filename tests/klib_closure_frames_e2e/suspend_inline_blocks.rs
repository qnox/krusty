//! PLATFORM: official-producer bodies whose suspend inline callee is expanded by several functions.

use super::{assert_official_dependency_sources_produced_with, common, DependencyConsumer};

/// A library built without the first-stage inliner keeps its inline calls as calls; its consumer
/// expands one suspend inline function's suspension block into more than one function.
#[test]
fn dependency_suspend_inline_blocks_expand_in_each_function_that_uses_them() {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let library = include_str!("../fixtures/klib_closure_frames/SuspendInlineBlocks.kt");
    let consumer_text = include_str!("../fixtures/klib_closure_frames/SuspendInlineBlocksConsumer.kt");
    let stem = "Consumer";
    let dependency = common::kotlinc_lib_out(&[("Library.kt", library)])
        .expect("reference compiler required for the dependency consumer oracle");
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[("Consumer.kt", consumer_text)],
            "fixture.ConsumerKt",
            &[dependency],
        ),
        "OK"
    );
    assert_official_dependency_sources_produced_with(
        library,
        &["-Xklib-ir-inliner=disabled"],
        &[(stem, consumer_text)],
        "SuspendInlineBlocks",
        &DependencyConsumer::Native,
    );
}
