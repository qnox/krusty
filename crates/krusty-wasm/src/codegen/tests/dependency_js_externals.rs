use super::{compile_program_with_provider, Entry, WasmBackend, WasmTarget};
use krusty::compiler::Backend;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

#[test]
fn serialized_external_property_and_method_run_against_the_javascript_host() {
    run_fixture(
        "klib_wasm_js_external",
        include_str!("../../../../../tests/fixtures/klib_wasm_js_external/Main.kt"),
    );
}

#[test]
fn serialized_external_functions_run_against_the_javascript_host() {
    run_fixture(
        "klib_wasm_js_external_function",
        include_str!("../../../../../tests/fixtures/klib_wasm_js_external_function/Main.kt"),
    );
}

/// The fixture's `host` library, built from the sources beside it by the newest supported
/// Kotlin/Wasm compiler and kept in the fixture cache.
fn host_klib(directory: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let names: &[&str] = if directory == "klib_wasm_js_external" {
        &["Producer.kt", "Pulse.kt"]
    } else {
        &["Producer.kt"]
    };
    let texts: Vec<String> = names
        .iter()
        .map(|name| std::fs::read_to_string(root.join(directory).join(name)).unwrap())
        .collect();
    let sources: Vec<(&str, &str)> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (*name, text.as_str()))
        .collect();
    let release = krusty_test_support::fixture_klib::whole_program_release();
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(
        krusty::compilation_target::CompilationTarget::WasmJs,
        krusty::kotlin_version::KotlinVersion::parse(&release).expect("a Kotlin release"),
    )
    .expect("the Kotlin/Wasm JS standard library of the producing release");
    krusty_test_support::fixture_klib::cached_wasm_js_library_file(
        &release, &stdlib, "host", &sources,
    )
    .unwrap_or_else(|error| panic!("build the {directory} fixture: {error}"))
}

fn run_fixture(directory: &str, main: &str) {
    let target = WasmTarget::Js;
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(directory);
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_or_reason(
        WasmBackend::new(target).compilation_target(),
    )
    .expect("the exact Wasm JS stdlib");
    let provider = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(stdlib, KlibStdlibSemantics::Wasm),
        KlibLibraryInput::dependency(host_klib(directory)),
    ])
    .expect("the Kotlin/Wasm dependency libraries");
    let (outputs, diagnostics) =
        compile_program_with_provider(target, Entry::Main, &[main], Box::new(provider));
    assert_eq!(diagnostics, Vec::<String>::new());
    let output_dir = std::env::temp_dir().join(format!(
        "krusty-dependency-js-externals-{directory}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&output_dir).unwrap();
    for (name, bytes) in &outputs {
        std::fs::write(output_dir.join(name), bytes).unwrap();
    }
    let loader = outputs
        .iter()
        .find(|(name, _)| name.ends_with(".mjs"))
        .expect("a JavaScript loader");
    let output = std::process::Command::new("node")
        .arg("--import")
        .arg(fixture.join("Host.mjs"))
        .arg(output_dir.join(&loader.0))
        .output()
        .expect("Node runs the generated loader");
    std::fs::remove_dir_all(&output_dir).unwrap();
    assert!(
        output.status.success(),
        "the Wasm program exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "OK\n");
    assert_eq!(output.stderr, b"");
}

#[test]
fn a_source_external_with_a_module_does_not_import_a_global_function() {
    let target = WasmTarget::Js;
    let source = r#"
        @file:OptIn(kotlin.js.ExperimentalWasmJsInterop::class)
        import kotlin.js.JsModule
        @JsModule("host-module.mjs")
        external fun hostAdd(left: Int, right: Int): Int
        fun main() { println(hostAdd(1, 2)) }
    "#;
    let (outputs, diagnostics) = compile_program_with_provider(
        target,
        Entry::Main,
        &[source],
        super::reference_stdlib(target),
    );
    assert!(outputs.is_empty());
    assert_eq!(
        diagnostics,
        ["krusty: the wasm backend does not support the bodiless function `hostAdd` yet"]
    );
}

#[test]
fn a_source_external_with_jsfun_does_not_import_a_global_function() {
    let target = WasmTarget::Js;
    let source = r#"
        @file:OptIn(kotlin.js.ExperimentalWasmJsInterop::class)
        import kotlin.JsFun
        @JsFun("() => 13")
        external fun hostAnswer(): Int
        fun main() { println(hostAnswer()) }
    "#;
    let (outputs, diagnostics) = compile_program_with_provider(
        target,
        Entry::Main,
        &[source],
        super::reference_stdlib(target),
    );
    assert!(outputs.is_empty());
    assert_eq!(
        diagnostics,
        ["krusty: the wasm backend does not support the bodiless function `hostAnswer` yet"]
    );
}
