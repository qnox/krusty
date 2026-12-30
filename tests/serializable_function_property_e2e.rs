//! A property of a function type serializes as the open-polymorphic interface it is:
//! `PolymorphicSerializer(Function1::class)`, and `Function{N+1}` for a suspend function type on
//! the JVM. krusty had no serializer for it and rejected the file.
//!
//! The shared program, `tests/box_regressions/serialization/functionTypeProperty.kt`, runs on
//! every lane. The tests here compare the JVM classes with kotlinc's.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;
use super::serialization_test_support::both_compilers_box;

const PROGRAM: &str = include_str!("box_regressions/serialization/functionTypeProperty.kt");

#[test]
fn the_shared_function_property_program_runs_on_the_jvm() {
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
