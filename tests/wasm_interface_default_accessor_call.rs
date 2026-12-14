//! Wasm JS consumers linked against a specific producer archive by both compilers.

use super::{focused_wasm_lane_available, WasmLane};
use krusty::backend::{Artifact, Backend, Entry};
use krusty::diag::{DiagSink, DiagnosticNames};
use krusty::features::{LangFeatures, Session};
use krusty::frontend::PlatformProvider;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::source::SourceInput;
use krusty_wasm::WasmTarget;
use std::path::Path;
use std::process::Command;

#[test]
fn wasm_dependency_dispatches_a_delegated_call_of_an_inherited_accessor() {
    let name = "interfaceDefaultAccessor";
    let source = include_str!("fixtures/klib_interface_default_accessor_call/Main.kt");
    let library = &Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/klib_interface_default_accessor_call/interfaceDefaultAccessor.klib");
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, name) {
        return;
    }
    let backend = lane
        .backend(source)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let target = backend.compilation_target();
    let work =
        crate::common::scratch_dir().expect("allocate the Wasm dependency fixture directory");
    let entry = work.join("Main.kt");
    std::fs::write(&entry, source).expect("write the shared consumer");
    let reference = crate::reference_wasm_program::run_wasm_reference_program_with_libraries(
        target,
        &work,
        &[entry],
        &[],
        std::slice::from_ref(library),
    )
    .expect("the Kotlin/Wasm reference compiler is provisioned")
    .unwrap_or_else(|failure| panic!("{name} reference: {failure}"));
    assert_eq!(reference, "OK\n", "{name} reference stdout");

    let (artifacts, diagnostics) = emit_wasm_dependency(source, library, &backend);
    assert_eq!(diagnostics, "", "{name} Krusty diagnostics");
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Krusty program artifact");
    }
    let run = crate::common::run_freshly_written(
        Command::new("node")
            .arg("--no-warnings")
            .arg(work.join("consumer.mjs")),
    )
    .expect("run the Krusty Wasm program with Node.js");
    assert!(
        run.status.success(),
        "{name} Krusty run exited {}: {}",
        run.status,
        String::from_utf8_lossy(&run.stderr),
    );
    assert_eq!(run.stderr.as_slice(), b"", "{name} Krusty stderr");
    assert_eq!(
        run.stdout.as_slice(),
        reference.as_bytes(),
        "{name} Krusty stdout"
    );
    std::fs::remove_dir_all(work).expect("remove the Wasm dependency fixture directory");
}

fn emit_wasm_dependency(
    source: &str,
    library: &Path,
    backend: &impl Backend,
) -> (Vec<Artifact>, String) {
    let target = backend.compilation_target();
    let runtime = krusty::toolchain::klib_libraries_for(source, target)
        .expect("the exact Wasm JS runtime archives");
    let mut inputs = vec![KlibLibraryInput::platform_stdlib(
        krusty::toolchain::kotlin_stdlib_klib(target).expect("the exact Wasm JS stdlib"),
        KlibStdlibSemantics::Wasm,
    )];
    inputs.extend(runtime.into_iter().map(KlibLibraryInput::dependency));
    inputs.push(KlibLibraryInput::dependency(library.to_path_buf()));
    let libraries = KlibLibraries::open(&inputs).expect("open the producer and runtime archives");
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[SourceInput::kotlin(source).with_file_stem("Main")],
        PlatformProvider::new(target, Box::new(libraries.for_compilation())),
        &Session::new(LangFeatures::from_source_in_environment(source), "consumer"),
        &mut diags,
    );
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], backend, &mut diags);
    (
        artifacts,
        diags.render_all(&[("Main.kt", source)], DiagnosticNames::Hidden),
    )
}
