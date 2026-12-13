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
    let modules = krusty::conformance::split_modules(include_str!(
        "../box_regressions/multimodule/suspendInlineBlockUsedTwice.kt"
    ))
    .expect("the complete two-module regression");
    let [producer, consumer] = modules.as_slice() else {
        panic!("producer and consumer modules")
    };
    assert_eq!(consumer.deps, std::slice::from_ref(&producer.name));
    let ([(_, library)], [(stem, consumer_text)]) =
        (producer.files.as_slice(), consumer.files.as_slice())
    else {
        panic!("one complete producer file and one consumer file")
    };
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
        &[(stem.as_str(), consumer_text.as_str())],
        "SuspendInlineBlocks",
        &DependencyConsumer::Native,
    );
}
