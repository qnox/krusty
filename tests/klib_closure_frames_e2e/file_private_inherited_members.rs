//! PLATFORM: official-producer calls of members a file-private class inherits.

use super::{assert_official_dependency_sources, common, DependencyConsumer};

#[test]
fn dependency_file_private_classes_call_the_members_they_inherit() {
    assert_file_private_inheritance(
        include_str!("../box_regressions/multimodule/dependencyFilePrivateInheritedMembers.kt"),
        "DependencyFilePrivateInheritedMembers",
    );
}

/// A file-private class applies another file-private class to its generic superclass, so the
/// members it inherits are fake overrides whose parameter is that private class.
#[test]
fn dependency_fake_overrides_apply_a_class_private_to_their_file() {
    assert_file_private_inheritance(
        include_str!(
            "../box_regressions/multimodule/dependencyFakeOverrideAppliesFilePrivateClass.kt"
        ),
        "DependencyFakeOverrideAppliesFilePrivateClass",
    );
}

/// A file-private class inherits a member with a type parameter of its own, so the fake override's
/// id numbers that parameter after the class's.
#[test]
fn dependency_fake_overrides_keep_the_type_parameters_of_their_member() {
    assert_file_private_inheritance(
        include_str!("../box_regressions/multimodule/dependencyFakeOverrideOfGenericMember.kt"),
        "DependencyFakeOverrideOfGenericMember",
    );
}

/// A file-private abstract base keeps its constructor property and abstract member, and the
/// file-private classes extending it inherit and implement them.
#[test]
fn dependency_file_private_abstract_classes_pass_members_to_their_subclasses() {
    assert_file_private_inheritance(
        include_str!("../box_regressions/multimodule/dependencyFilePrivateAbstractClass.kt"),
        "DependencyFilePrivateAbstractClass",
    );
}

/// A file-private class carries the interface defaults it inherits, whether its own member calls
/// one or only dispatch through the interface reaches it.
#[test]
fn dependency_file_private_classes_implement_inherited_interface_defaults() {
    assert_file_private_inheritance(
        include_str!("../box_regressions/multimodule/dependencyFilePrivateInterfaceDefaults.kt"),
        "DependencyFilePrivateInterfaceDefaults",
    );
}

/// A library-private object and class carry the interface default only the consumer's call,
/// dispatched through the interface, reaches.
#[test]
fn dependency_private_classes_implement_defaults_only_the_consumer_dispatches_to() {
    assert_file_private_inheritance(
        include_str!(
            "../box_regressions/multimodule/dependencySourceDispatchedInterfaceDefaults.kt"
        ),
        "DependencySourceDispatchedInterfaceDefaults",
    );
}

/// A default a library-private class inherits, which the consumer knows of only as a
/// declaration its public subclass overrides, is one nothing dispatches to: it has no body.
#[test]
fn dependency_private_classes_leave_out_defaults_known_only_as_declarations() {
    assert_file_private_inheritance(
        include_str!("../box_regressions/multimodule/dependencyHeaderOnlyInterfaceDefaults.kt"),
        "DependencyHeaderOnlyInterfaceDefaults",
    );
}

fn assert_file_private_inheritance(source: &str, fixture_name: &str) {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules =
        krusty::conformance::split_modules(source).expect("the complete two-module regression");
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
    assert_official_dependency_sources(
        library,
        &[(stem.as_str(), consumer_text.as_str())],
        fixture_name,
        &DependencyConsumer::Native,
    );
}
