//! A Native or Wasm compilation of the same sources is the same bytes every time, whatever the
//! process's hash seeds, so a build can be cached and compared. The KLIB dependency bodies are
//! lowered by code the targets share, so each target is pinned.

use super::common;

fn program(files: usize) -> Vec<(String, String)> {
    (0..files)
        .map(|index| {
            let source = format!(
                "val table{index} = listOf(\"a{index}\", \"b\").map {{ it.length + {index} }}\n\
                 val ordered{index}: Comparator<String> = String.CASE_INSENSITIVE_ORDER\n\
                 fun use{index}(f: (Int) -> String, g: (String, Int) -> Boolean): String =\n\
                 \x20   f(table{index}.sum()) + setOf(\"x\", \"y\").joinToString() +\n\
                 \x20   mapOf({index} to \"v\").entries.joinToString() + g(\"s\", {index})\n"
            );
            let source = if index == 0 {
                format!("{source}fun box(): String = \"OK\"\n")
            } else {
                source
            };
            (format!("F{index}"), source)
        })
        .collect()
}

#[test]
fn native_objects_are_identical_across_compilations() {
    let owned = program(200);
    let sources: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let target = krusty_native::NativeTarget::host().expect("a Native host");
    let first = common::native_objects(&sources, target, None);
    let first = match first {
        Ok(first) => first,
        Err(common::native_backend::NativeBox::Unavailable) => return,
        Err(other) => panic!("the program must compile: {other:?}"),
    };
    // Each compilation's hash maps draw their own random keys, so a few compilations are a few
    // independent orders.
    for _ in 0..4 {
        let again = common::native_objects(&sources, target, None).expect("a later compilation");
        assert_eq!(first.len(), again.len());
        for (index, (a, b)) in first.iter().zip(&again).enumerate() {
            assert!(a == b, "object {index} differs between compilations");
        }
    }
}

/// A coroutine program pulls `kotlin.Result` in from the standard library, a value class whose
/// members each need a box-reading bridge. The bridges are defined from one lookup of the class
/// tables, so their order is the order those are visited in.
#[test]
fn native_value_class_bridges_are_laid_out_in_one_order() {
    let source = "import kotlin.coroutines.*\n\
        import kotlin.coroutines.intrinsics.*\n\
        var parked: Continuation<Int>? = null\n\
        var observed: Any? = \"unset\"\n\
        class Gauge {\n\
        \x20   suspend fun count(): Int =\n\
        \x20       suspendCoroutineUninterceptedOrReturn { parked = it; COROUTINE_SUSPENDED }\n\
        \x20   suspend fun tick(): Unit { count() }\n\
        }\n\
        class Observer : Continuation<Unit> {\n\
        \x20   override val context: CoroutineContext get() = EmptyCoroutineContext\n\
        \x20   override fun resumeWith(result: Result<Unit>) { observed = result.getOrNull() }\n\
        }\n\
        fun box(): String {\n\
        \x20   Gauge::tick.startCoroutine(Gauge(), Observer())\n\
        \x20   parked!!.resume(7)\n\
        \x20   return if (observed === Unit) \"OK\" else \"observed $observed\"\n\
        }\n";
    let sources = [("Coroutines", source)];
    let target = krusty_native::NativeTarget::host().expect("a Native host");
    let first = match common::native_objects(&sources, target, None) {
        Ok(first) => first,
        Err(common::native_backend::NativeBox::Unavailable) => return,
        Err(other) => panic!("the program must compile: {other:?}"),
    };
    for _ in 0..8 {
        let again = common::native_objects(&sources, target, None).expect("a later compilation");
        assert_eq!(first.len(), again.len());
        for (index, (a, b)) in first.iter().zip(&again).enumerate() {
            assert!(a == b, "object {index} differs between compilations");
        }
    }
}

fn wasm_artifacts(
    sources: &[(&str, &str)],
    target: krusty_wasm::WasmTarget,
) -> Vec<(String, Vec<u8>)> {
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

    let compilation_target = match target {
        krusty_wasm::WasmTarget::Js => krusty::compilation_target::CompilationTarget::WasmJs,
        krusty_wasm::WasmTarget::Wasi => krusty::compilation_target::CompilationTarget::WasmWasi,
    };
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(compilation_target)
        .expect("the exact target's stdlib");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open the target stdlib");
    let stems = common::source_set_compile::source_stems(sources);
    let inputs = common::source_set_compile::source_inputs(sources, &stems, 0, None);
    let session = krusty::features::Session::new(
        krusty::features::LangFeatures::from_environment(),
        "reproducible",
    );
    let mut diags = krusty::diag::DiagSink::new();
    let backend = krusty_wasm::WasmBackend::new(target).with_entry(krusty::backend::Entry::Box);
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(compilation_target, Box::new(libraries)),
        &session,
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert!(
        diags
            .diags
            .iter()
            .all(|d| d.severity != krusty::diag::Severity::Error),
        "the program must compile: {:?}",
        diags.diags.first().map(|d| d.msg.clone())
    );
    artifacts
}

#[test]
fn wasm_modules_are_identical_across_compilations() {
    let owned = program(200);
    let sources: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    for target in [krusty_wasm::WasmTarget::Js, krusty_wasm::WasmTarget::Wasi] {
        let first = wasm_artifacts(&sources, target);
        assert!(!first.is_empty());
        for _ in 0..4 {
            let again = wasm_artifacts(&sources, target);
            assert_eq!(
                first.iter().map(|(name, _)| name).collect::<Vec<_>>(),
                again.iter().map(|(name, _)| name).collect::<Vec<_>>()
            );
            for ((name, a), (_, b)) in first.iter().zip(&again) {
                assert!(a == b, "{name} differs between compilations");
            }
        }
    }
}
