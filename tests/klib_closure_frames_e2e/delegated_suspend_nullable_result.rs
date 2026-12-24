//! PLATFORM: a dependency interface suspend default with a nullable result, implemented by delegation.

use super::{assert_official_dependency_sources_produced_with, common, DependencyConsumer};

/// A dependency interface's suspend default returns `E?`; a generic class implements the interface
/// by delegation (as `ChannelCoroutine` does `ReceiveChannel`), and a dependency body calls it.
#[test]
fn delegated_suspend_nullable_result_is_called_from_dependency_bodies() {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules = krusty::conformance::split_modules(include_str!(
        "../box_regressions/multimodule/dependencyDelegatedSuspendNullableResult.kt"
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
        &[],
        &[(stem.as_str(), consumer_text.as_str())],
        "DependencyDelegatedSuspendNullableResult",
        &DependencyConsumer::Native,
    );
}
