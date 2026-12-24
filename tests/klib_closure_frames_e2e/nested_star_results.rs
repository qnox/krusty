//! PLATFORM: official-producer bodies whose call through a star-projected receiver is typed at the
//! lower bound of a contravariant slot.

use super::{assert_official_dependency_sources_produced_with, common, DependencyConsumer};

/// A member read through `Holder<*>` is `Sink<Box<E>>` with the star captured. Kotlinc types the call
/// `Sink<Box<Nothing>>`: the argument of the contravariant `Sink<in T>` is written, so the capture
/// nested in the covariant `Box<out T>` reads as its lower bound.
#[test]
fn a_call_through_a_star_receiver_reads_a_contravariant_result_at_its_lower_bound() {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules = krusty::conformance::split_modules(include_str!(
        "../box_regressions/multimodule/dependencyNestedStarContravariantResult.kt"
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
        "DependencyNestedStarContravariantResult",
        &DependencyConsumer::Native,
    );
}
