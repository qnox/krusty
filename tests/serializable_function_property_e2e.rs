//! A property of a function type serializes as the open-polymorphic interface it is:
//! `PolymorphicSerializer(Function1::class)`, and `Function{N+1}` for a suspend function type on
//! the JVM. krusty had no serializer for it and rejected the file.
//!
//! The program runs on the JVM here and its classes are compared with kotlinc's. It joins the
//! shared box regressions once the Wasm backends can call a library serializer through
//! `SerializationStrategy`, which they decline today.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;
use super::serialization_test_support::both_compilers_box;

const PROGRAM: &str =
    include_str!("fixtures/serialization_function_properties/functionTypeProperty.kt");

#[test]
fn the_function_property_program_runs_on_the_jvm() {
    assert_eq!(both_compilers_box(PROGRAM, "function_property"), "OK");
}

#[test]
fn a_function_typed_property_gets_kotlincs_polymorphic_serializer() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    for class in ["Box", "Box$$serializer", "Box$Companion"] {
        let built = compare_with_kotlinc_plugin(
            "FunctionProperty",
            PROGRAM,
            class,
            &runtime,
            "25",
            &switches,
        )
        .expect("the reference compiler and javap must be available to this regression");
        assert!(
            built.krusty_bytes == built.reference_bytes,
            "{class}.class differs from kotlinc's"
        );
    }
}
