//! PLATFORM: official-producer serialized inline property accessors and Native dependency
//! execution.
//!
//! The program is the shared `multimodule/dependencyInlineAccessorCall.kt` regression. A body that
//! assigns through an inline accessor of another class expands the accessor's serialized body; this
//! leaf runs the consumer against the bodies kotlinc-native serialized, after the JVM oracle.

use super::{assert_official_dependency_closures_with_oracle, DependencyConsumer};
use crate::common;

#[test]
fn serialized_inline_accessors_expand_in_a_dependency_body() {
    let source = include_str!("../box_regressions/multimodule/dependencyInlineAccessorCall.kt");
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
        "SerializedInlineAccessorCall",
        &DependencyConsumer::Native,
        || {
            let dependency = common::kotlinc_lib_out(&[("Library.kt", library_source.as_str())])
                .expect("reference compiler required for the inline accessor library");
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
