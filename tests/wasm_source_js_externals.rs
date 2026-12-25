//! Source-declared external functions at the JavaScript host boundary.

use super::*;
use krusty::backend::Backend;

#[test]
fn source_external_functions_run_against_the_javascript_host() {
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    assert!(focused_wasm_lane_available(&lane, "wasmSourceJsExternal"));
    let fixture = Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/wasm_source_js_external");
    let main = fixture.join("Main.kt");
    let host = fixture.join("Host.mjs");
    let source = std::fs::read_to_string(&main).unwrap();
    let backend = lane.backend(&source).unwrap().with_entry(Entry::Main);
    let work = crate::common::scratch_dir().unwrap();
    let oracle = crate::reference_wasm_program::run_wasm_reference_program_with_host(
        backend.compilation_target(),
        &work,
        &[main],
        &[],
        &[],
        Some(&host),
    )
    .expect("the pinned Kotlin/Wasm compiler is provisioned")
    .expect("the reference host program runs");
    let mut diags = krusty::diag::DiagSink::new();
    let target = backend.compilation_target();
    let libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            krusty::toolchain::kotlin_stdlib_klib(target).unwrap(),
            krusty::klib_libraries::KlibStdlibSemantics::Wasm,
        ),
    ])
    .unwrap();
    let inputs = [krusty::source::SourceInput::kotlin(&source).with_file_stem("Main")];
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
            &[("Main.kt", &source)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    assert_eq!(artifacts.len(), 2);
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).unwrap();
    }
    let output =
        crate::reference_wasm_program::run_wasm_program(&work.join("box.mjs"), Some(&host));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stderr, b"");
    assert_eq!(output.stdout, oracle.as_bytes());
    std::fs::remove_dir_all(work).unwrap();
}
