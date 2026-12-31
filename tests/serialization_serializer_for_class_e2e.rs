//! `@Serializer(forClass = X::class)`: a class that serves as the serializer of another class.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;
use super::serialization_test_support::both_compilers_box;

/// Objects that write every member; the annotation alone makes each a `KSerializer<Point>`.
const WRITTEN_MEMBERS: &str = include_str!("box_regressions/serialization/serializerForClass.kt");

/// An object that leaves `descriptor` to the plugin.
const GENERATED_DESCRIPTOR: &str =
    include_str!("box_regressions/serialization/serializerForClassDescriptor.kt");

#[test]
fn a_descriptor_left_out_describes_the_served_class() {
    assert_eq!(
        both_compilers_box(GENERATED_DESCRIPTOR, "serializer_for_class_descriptor"),
        "OK"
    );
}

#[test]
fn a_generated_descriptor_matches_kotlinc_bytecode() {
    assert_matches_kotlinc(
        "SerializerForClassDescriptor",
        GENERATED_DESCRIPTOR,
        &["PointSerializer"],
    );
}

#[test]
fn the_annotated_object_is_a_serializer_of_the_class() {
    assert_eq!(
        both_compilers_box(WRITTEN_MEMBERS, "serializer_for_class"),
        "OK"
    );
}

#[test]
fn the_annotated_objects_match_kotlinc_bytecode() {
    assert_matches_kotlinc(
        "SerializerForClass",
        WRITTEN_MEMBERS,
        &["PointSerializer", "Listed", "Based", "Written"],
    );
}

fn assert_matches_kotlinc(name: &str, source: &str, classes: &[&str]) {
    let (plugin, cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime are provisioned for byte comparisons");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    for class in classes {
        let built = compare_with_kotlinc_plugin(name, source, class, &cp, "25", &extra)
            .expect("reference kotlinc and javap are available");
        assert!(
            built.krusty_bytes == built.reference_bytes,
            "{class} differs from kotlinc:\n--- kotlinc\n{}\n--- krusty\n{}",
            built.reference,
            built.krusty
        );
    }
}
