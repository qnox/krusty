//! A property of a function type serializes as the open-polymorphic interface it is:
//! `PolymorphicSerializer(Function1::class)`, and `Function{N+1}` for a suspend function type on
//! the JVM. krusty had no serializer for it and rejected the file.
//!
//! A `@Contextual` one is a `ContextualSerializer` over that interface, with the polymorphic
//! serializer as its fallback and the parameter and return types as its type arguments, so a
//! `Unit` among them needs `UnitSerializer`, as a `Unit` property does.
//!
//! The shared programs under `tests/box_regressions/serialization/` run on every lane. The tests
//! here compare the JVM classes with kotlinc's.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;
use super::serialization_test_support::both_compilers_box;

const PROGRAM: &str = include_str!("box_regressions/serialization/functionTypeProperty.kt");
const ANNOTATED: &str = include_str!("box_regressions/serialization/annotatedFunctionProperty.kt");

#[test]
fn the_shared_function_property_program_runs_on_the_jvm() {
    assert_eq!(both_compilers_box(PROGRAM, "function_property"), "OK");
}

#[test]
fn the_shared_annotated_function_property_program_runs_on_the_jvm() {
    assert_eq!(
        both_compilers_box(ANNOTATED, "annotated_function_property"),
        "OK"
    );
}

/// Compare each of `classes` of `program` with kotlinc's, byte for byte.
fn assert_classes_match_kotlinc(name: &str, program: &str, classes: &[&str]) {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    for class in classes {
        let built = compare_with_kotlinc_plugin(name, program, class, &runtime, "25", &switches)
            .expect("the reference compiler and javap must be available to this regression");
        assert!(
            built.krusty_bytes == built.reference_bytes,
            "{class}.class differs from kotlinc's"
        );
    }
}

#[test]
fn a_function_typed_property_gets_kotlincs_polymorphic_serializer() {
    assert_classes_match_kotlinc(
        "FunctionProperty",
        PROGRAM,
        &["Box", "Box$$serializer", "Box$Companion"],
    );
}

#[test]
fn an_annotated_function_typed_property_gets_kotlincs_serializer() {
    assert_classes_match_kotlinc(
        "AnnotatedFunctionProperty",
        ANNOTATED,
        &[
            "Contextually",
            "Contextually$$serializer",
            "Contextually$Companion",
            "Polymorph",
            "Polymorph$$serializer",
            "Polymorph$Companion",
            "Generic",
            "Generic$$serializer",
            "Generic$Companion",
            "UnitProperties",
            "Spelt",
            "Spelt$$serializer",
            "Spelt$Companion",
            "TokenSerializer",
            "Used",
            "Used$$serializer",
            "Used$Companion",
            "Uncached",
            "Uncached$$serializer",
            "Uncached$Companion",
            "UnitProperties$$serializer",
            "UnitProperties$Companion",
        ],
    );
}
