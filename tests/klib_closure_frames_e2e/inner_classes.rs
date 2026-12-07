//! PLATFORM: official-producer inner classes whose instances hold their outer instance.

use super::{assert_official_dependency_sources_produced_with, common, DependencyConsumer};

/// A library body and a consumer construct inner classes of a library class; their members read
/// the outer instance, its state and the type parameters the inner class captures.
#[test]
fn dependency_inner_classes_hold_their_outer_instance() {
    inner_class_program_runs(
        include_str!("../box_regressions/multimodule/dependencyInnerClasses.kt"),
        &[],
        "DependencyInnerClasses",
    );
}

/// Lambdas in a private inner class's members read the outer class's `this`: one passed to an
/// inline function the library leaves for its consumer to expand, one the member returns.
#[test]
fn dependency_inner_class_lambdas_capture_the_outer_instance() {
    inner_class_program_runs(
        include_str!("../box_regressions/multimodule/dependencyInnerClassLambdaOuterReceiver.kt"),
        &["-Xklib-ir-inliner=disabled"],
        "DependencyInnerClassLambdaOuterReceiver",
    );
}

/// Run the two-module `program` through kotlinc on the JVM, then on Native against its library
/// produced with `producer_flags`.
fn inner_class_program_runs(program: &str, producer_flags: &[&str], fixture_name: &str) {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules =
        krusty::conformance::split_modules(program).expect("the complete two-module regression");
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
        producer_flags,
        &[(stem.as_str(), consumer_text.as_str())],
        fixture_name,
        &DependencyConsumer::Native,
    );
}
