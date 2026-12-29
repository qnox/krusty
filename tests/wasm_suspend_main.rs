//! A program starting in a `suspend fun main`, compared with the reference Kotlin/Wasm compiler's.

use super::*;
use krusty::backend::Backend;

/// `main` completes in place.
const COMPLETES: &str = r#"suspend fun main() {
    println("OK")
}
"#;

/// `main` reads its context, is resumed where it suspends, and then suspends for good.
const SUSPENDS: &str = r#"import kotlin.coroutines.*

var parked: Continuation<String>? = null

suspend fun park(): String = suspendCoroutine { parked = it }

suspend fun answer(): String = suspendCoroutine { it.resume("O") }

suspend fun main() {
    println(coroutineContext)
    println(answer() + "K")
    println(park())
    println("never resumed")
}
"#;

/// The program's output, built by krusty and by the reference compiler.
fn run_both(lane: &WasmLane, stem: &str, source: &str) -> (String, String) {
    let work = crate::common::scratch_dir().unwrap().join(stem);
    std::fs::create_dir_all(&work).unwrap();
    let file = work.join("Main.kt");
    std::fs::write(&file, source).unwrap();
    let backend = lane.backend(source).unwrap().with_entry(Entry::Main);
    let target = backend.compilation_target();
    let oracle = crate::reference_wasm_program::run_wasm_reference_program(target, &work, &[file])
        .expect("the pinned Kotlin/Wasm compiler is provisioned")
        .expect("the reference program runs");
    let mut diags = krusty::diag::DiagSink::new();
    let libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            krusty::toolchain::kotlin_stdlib_klib(target).unwrap(),
            krusty::klib_libraries::KlibStdlibSemantics::Wasm,
        ),
    ])
    .unwrap();
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem("Main")];
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(target, Box::new(libraries.for_compilation())),
        &krusty::features::Session::new(krusty::features::LangFeatures::from_environment(), "box"),
        &mut diags,
    );
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], &backend, &mut diags);
    assert_eq!(
        diags.render_all(
            &[("Main.kt", source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    assert_eq!(artifacts.len(), 2);
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).unwrap();
    }
    let output = crate::reference_wasm_program::run_wasm_program(&work.join("box.mjs"), None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8(output.stdout).unwrap();
    std::fs::remove_dir_all(work).unwrap();
    (printed, oracle)
}

#[test]
fn a_suspend_main_starts_the_program() {
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, "wasmSuspendMain") {
            continue;
        }
        for (stem, source, expected) in [
            ("completes", COMPLETES, "OK\n"),
            ("suspends", SUSPENDS, "EmptyCoroutineContext\nOK\n"),
        ] {
            let (krusty, kotlinc) = run_both(&lane, stem, source);
            assert_eq!(kotlinc, expected, "{stem}");
            assert_eq!(krusty, kotlinc, "{stem}");
        }
    }
}
