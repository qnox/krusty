//! PLATFORM-SPECIFIC: verifies JVM bytecode disassembly (`javap`) of
//! `kotlinx.serialization.serializer<T>()` against `kotlinc` (including `kotlinx-serialization-json-jvm`'s
//! `JsonElement`, whose KLIB body lowering is outside this change) without emitting a
//! `SingletonValue` against `kotlinx/serialization/SerializersKt`.
//!
//! The portable cross-backend runtime regression lives in
//! `tests/box_regressions/serialization/intrinsicSerializerCall.kt`.

use super::common::{compare_with_kotlinc_plugin, kotlinc_lib_dir, method_instructions};
use super::serialization_test_support::{reference_dependency, runtime_jars};

const PORTABLE_REGRESSION: &str =
    include_str!("box_regressions/serialization/intrinsicSerializerCall.kt");

fn dependency_source() -> String {
    let modules = krusty::conformance::split_modules(PORTABLE_REGRESSION)
        .expect("intrinsicSerializerCall.kt declares dependency and main modules");
    let [library, _main] = modules.as_slice() else {
        panic!("expected dependency and main modules");
    };
    let [(_, source)] = library.files.as_slice() else {
        panic!("expected a single dependency source file");
    };
    source.clone()
}

fn clinit_call_rows(disassembly: &str) -> Vec<String> {
    method_instructions(disassembly, "static {};")
        .into_iter()
        .filter_map(|row| row.split_once(": ").map(|(_, code)| code.to_string()))
        .filter(|code| {
            [
                "getstatic",
                "invokevirtual",
                "invokespecial",
                "invokestatic",
                "invokeinterface",
                "new",
            ]
            .iter()
            .any(|opcode| code.starts_with(opcode))
        })
        .collect()
}

#[test]
fn external_intrinsic_serializer_bytecode_matches_kotlinc() {
    let plugin = kotlinc_lib_dir()
        .expect("the reference compiler must be provisioned")
        .join("kotlinx-serialization-compiler-plugin.jar");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    let dependency = dependency_source();
    let mut classpath = vec![reference_dependency(
        &dependency,
        "external_intrinsic_serializer_bytes",
    )];
    classpath.extend(runtime_jars());
    let src = "import dep.Reading
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.serializer

object Descriptor {
    val module = EmptySerializersModule()
    val moduleJson: KSerializer<JsonElement> = module.serializer()
    val moduleReading: KSerializer<Reading> = module.serializer()
    val json: KSerializer<JsonElement> = serializer()
    val jsonNullable: KSerializer<JsonElement?> = serializer()
    val reading: KSerializer<Reading> = serializer()
    val listJson: KSerializer<List<JsonElement>> = serializer()
    val number: KSerializer<Int> = serializer()
}
";
    let built = compare_with_kotlinc_plugin(
        "ExternalIntrinsicSerializerBytes",
        src,
        "Descriptor",
        &classpath,
        "25",
        &extra,
    )
    .expect("the reference compiler and javap must be available to this regression");
    let want = clinit_call_rows(&built.reference);
    let got = clinit_call_rows(&built.krusty);
    assert!(
        want.iter()
            .any(|row| row.contains("JsonElement$Companion.serializer"))
            && want
                .iter()
                .any(|row| row.contains("dep/Reading$Companion.serializer"))
            && !want
                .iter()
                .any(|row| row.contains("kotlinx/serialization/SerializersKt")),
        "kotlinc contract: calls companion accessors rather than kotlinx/serialization/SerializersKt (want={want:#?}):\n{}",
        built.reference
    );
    assert_eq!(
        got, want,
        "intrinsic serializer static initializer instructions (got={got:#?}):\n{}",
        built.krusty
    );
}
