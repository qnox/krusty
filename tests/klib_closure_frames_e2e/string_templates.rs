//! PLATFORM: official-producer serialized string templates and Native dependency execution.
//!
//! The program is the shared `multimodule/dependencyConcatenatedStringTemplate.kt` regression,
//! which every lane runs from krusty's own library. kotlinc serializes a template concatenated
//! with another string as one template nested in another; this leaf runs the consumer against
//! the bodies kotlinc-native serialized, after the JVM oracle.

use super::{assert_official_dependency_closures_with_oracle, DependencyConsumer};
use crate::common;

#[test]
fn serialized_nested_string_templates_concatenate_every_part() {
    let source =
        include_str!("../box_regressions/multimodule/dependencyConcatenatedStringTemplate.kt");
    let modules = krusty::conformance::split_modules(source).expect("the complete module graph");
    let [library, consumer] = modules.as_slice() else {
        panic!("the program declares a library and its consumer");
    };
    let [(_, library_source)] = library.files.as_slice() else {
        panic!("the library declares one file");
    };
    let [(_, consumer_text)] = consumer.files.as_slice() else {
        panic!("the consumer declares one file");
    };
    assert_official_dependency_closures_with_oracle(
        library_source,
        consumer_text,
        "SerializedNestedStringTemplate",
        &DependencyConsumer::Native,
        || {
            let dependency = common::kotlinc_lib_out(&[("Library.kt", library_source.as_str())])
                .expect("reference compiler required for the string template library");
            assert_eq!(
                common::kotlinc_box_files_result_with_classpath(
                    &[("Consumer.kt", consumer_text.as_str())],
                    "fixture.ConsumerKt",
                    &[dependency],
                ),
                "OK"
            );
        },
    );
}

#[test]
fn serialized_templates_of_literal_text_alone_lower_as_their_constant() {
    let source = include_str!("../box_regressions/multimodule/dependencyLiteralStringTemplate.kt");
    let modules = krusty::conformance::split_modules(source).expect("the complete module graph");
    let [library, consumer] = modules.as_slice() else {
        panic!("the program declares a library and its consumer");
    };
    let [(_, library_source)] = library.files.as_slice() else {
        panic!("the library declares one file");
    };
    let [(_, consumer_text)] = consumer.files.as_slice() else {
        panic!("the consumer declares one file");
    };
    assert_official_dependency_closures_with_oracle(
        library_source,
        consumer_text,
        "SerializedLiteralStringTemplate",
        &DependencyConsumer::Native,
        || {
            let dependency = common::kotlinc_lib_out(&[("Library.kt", library_source.as_str())])
                .expect("reference compiler required for the string template library");
            assert_eq!(
                common::kotlinc_box_files_result_with_classpath(
                    &[("Consumer.kt", consumer_text.as_str())],
                    "fixture.ConsumerKt",
                    &[dependency],
                ),
                "OK"
            );
        },
    );
}
