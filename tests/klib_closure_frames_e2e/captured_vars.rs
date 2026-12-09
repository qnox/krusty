//! PLATFORM: official-producer bodies whose lambdas capture and assign the `var`s around them.

use super::{assert_official_dependency_sources_produced_with, common, DependencyConsumer};

/// Library lambdas read and assign the `var`s around them: one passed to an inline function the
/// library keeps as a call (built without the first-stage inliner, as a release of an earlier
/// compiler is), ordinary closures, a `var` assigned after a closure captured it, a lambda
/// nested in another, a `val` a lambda called in place initializes, and objects that read and
/// write the `var`s around them.
#[test]
fn dependency_lambdas_share_the_vars_they_capture() {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules = krusty::conformance::split_modules(include_str!(
        "../box_regressions/multimodule/dependencyCapturedVars.kt"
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
        "DependencyCapturedVars",
        &DependencyConsumer::Native,
    );
}
