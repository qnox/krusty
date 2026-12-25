//! The JVM-only declaration checks (signature clashes, a misplaced `@JvmStatic`) report nothing for
//! Kotlin/Native and Kotlin/Wasm, as kotlinc does.

use crate::common;
use krusty::diag::DiagSink;
use krusty::source::SourceInput;

/// Two functions with one JVM erasure, and a member that takes an inherited method's erasure.
const CLASHING: &str = "fun box(): String = \"OK\"\n\
    fun f(list: List<String>) {}\n\
    fun f(list: List<Int>) {}\n\
    open class Base {\n    fun take(values: List<String>) {}\n}\n\
    class Derived : Base() {\n    fun take(values: List<Int>) {}\n}\n";

fn wasm_diagnostics(source: &str, target: krusty_wasm::WasmTarget) -> String {
    use krusty::compilation_target::CompilationTarget;
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

    let sources = [("clash.kt", source)];
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(match target {
        krusty_wasm::WasmTarget::Js => CompilationTarget::WasmJs,
        krusty_wasm::WasmTarget::Wasi => CompilationTarget::WasmWasi,
    })
    .expect("the exact target's stdlib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open the target stdlib");
    let backend = krusty_wasm::WasmBackend::new(target).with_entry(krusty::backend::Entry::Box);
    let stems = common::source_set_compile::source_stems(&sources);
    let inputs: Vec<SourceInput<'_>> =
        common::source_set_compile::source_inputs(&sources, &stems, 0, None);
    let session = krusty::features::Session::default();
    let mut diags = DiagSink::new();
    common::on_compiler_thread(|| {
        let analysis = krusty::frontend::analyze_source_set_streaming(
            &inputs,
            krusty::frontend::PlatformProvider::new(
                krusty::compiler::Backend::compilation_target(&backend),
                Box::new(libraries),
            ),
            &session,
            &mut diags,
        );
        krusty::compiler::emit_analyzed_transforming(
            analysis,
            &stems,
            &backend,
            None,
            &mut diags,
            &mut |_, _| {},
        );
    });
    diags.render_all(&sources, krusty::diag::DiagnosticNames::Rendered)
}

#[test]
fn jvm_signature_clashes_are_not_reported_for_wasm() {
    for target in krusty_wasm::WasmTarget::ALL {
        assert_eq!(wasm_diagnostics(CLASHING, target), "", "{}", target.name());
    }
}

/// `@JvmStatic` on a member of an ordinary class, which only a JVM compilation rejects.
const MISPLACED_JVM_STATIC: &str = "fun box(): String = \"OK\"\n\
    class Host {\n    @kotlin.jvm.JvmStatic\n    fun f() {}\n}\n";

#[test]
fn a_misplaced_jvm_static_is_not_reported_for_wasm() {
    for target in krusty_wasm::WasmTarget::ALL {
        assert_eq!(
            wasm_diagnostics(MISPLACED_JVM_STATIC, target),
            "",
            "{}",
            target.name()
        );
    }
}

#[test]
fn jvm_signature_clashes_are_not_reported_for_native() {
    assert_native_compiles(CLASHING);
}

#[test]
fn a_misplaced_jvm_static_is_not_reported_for_native() {
    assert_native_compiles(MISPLACED_JVM_STATIC);
}

fn assert_native_compiles(source: &str) {
    let Some(target) = krusty_native::NativeTarget::host() else {
        return;
    };
    match common::native_objects(&[("clash.kt", source)], target, None) {
        Ok(objects) => assert!(!objects.is_empty()),
        // This build has no Native toolchain: the one environment skip.
        Err(common::native_backend::NativeBox::Unavailable) => {}
        Err(other) => panic!("Native did not compile the clashing sources: {other:?}"),
    }
}
