//! A library class whose constructor delegates to a secondary constructor of its library
//! superclass, run against the official Native producer. The complete portable Kotlin input stays
//! in the shared multi-module corpus.

use super::kotlin_box_native_conformance::run_native_against_official_producer;

#[test]
fn native_official_dependency_class_delegates_to_its_superclass_secondary_constructor_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyClassDelegatesToItsSuperclassSecondaryConstructor.kt"
        ),
        "DependencyClassDelegatesToItsSuperclassSecondaryConstructor",
    );
}
