//! PLATFORM-SPECIFIC: the Wasm import runner compares consumers of the same Kotlin/Wasm 2.0 KLIB.
//! The complete portable Kotlin source and behavior also run through the shared corpus.

use super::*;

#[test]
fn wasm_legacy_dependency_executes_a_secondary_value_class_constructor() {
    compare_legacy_value_constructor(
        "legacyValueSecondaryConstruction",
        include_str!("box_regressions/multimodule/dependencyValueClassSecondaryConstruction.kt"),
        "valueSecondary",
    );
}

#[test]
fn wasm_legacy_dependency_returns_initialized_secondary_value_class() {
    compare_legacy_value_constructor(
        "legacyValueSecondaryReturns",
        include_str!("box_regressions/multimodule/dependencyValueClassSecondaryEarlyReturns.kt"),
        "earlyReturn",
    );
}

fn compare_legacy_value_constructor(case: &str, source: &str, library: &str) {
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, case) {
        return;
    }
    let prepared = krusty::conformance::prepare_test_source(source, lane.test_target());
    let modules =
        krusty::conformance::split_modules(&prepared).expect("the shared two-module program");
    let [producer, consumer] = modules.as_slice() else {
        panic!("one producer and one consumer");
    };
    let [(_, main)] = consumer.files.as_slice() else {
        panic!("the complete consumer is in one file");
    };
    let main = format!("{main}\nfun main() {{ println(box()) }}\n");
    let backend = lane
        .backend(&main)
        .expect("the Wasm compiler options")
        .with_entry(Entry::Main);
    let work =
        crate::common::scratch_dir().expect("allocate the archived dependency fixture directory");
    let consumer_path = work.join("Main.kt");
    let [(_, producer_source)] = producer.files.as_slice() else {
        panic!("the complete producer is in one file");
    };
    let archive =
        crate::fixture_klib_support::wasm_js_klib("2.0.0", library, &[("Lib.kt", producer_source)]);
    let library_path = work.join(format!("{library}.klib"));
    std::fs::write(&consumer_path, &main).expect("write the reference consumer");
    std::fs::write(&library_path, archive).expect("write the Kotlin/Wasm 2.0.0 archive");
    let reference = crate::reference_wasm_program::run_wasm_reference_program_with_libraries(
        backend.compilation_target(),
        &work,
        &[consumer_path],
        &[],
        std::slice::from_ref(&library_path),
    )
    .expect("the exact Wasm reference compiler is provisioned")
    .expect("the archived dependency reference program runs");
    assert_eq!(reference, "OK\n");

    let stems = ["Main".to_owned()];
    let inputs = [krusty::source::SourceInput::kotlin(&main).with_file_stem(&stems[0])];
    let (artifacts, diags) = emit_dependency_consumer(library_path, &inputs, &stems, &backend);
    assert_eq!(
        diags.render_all(&[("Main.kt", &main)], krusty::diag::DiagnosticNames::Hidden),
        ""
    );
    for (name, bytes) in artifacts {
        std::fs::write(work.join(name), bytes).expect("write the Wasm program artifact");
    }
    let run = crate::common::run_freshly_written(
        Command::new("node")
            .arg("--no-warnings")
            .arg(work.join("box.mjs")),
    )
    .expect("run the Wasm program with Node.js");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stderr.as_slice(), b"");
    assert_eq!(run.stdout.as_slice(), reference.as_bytes());
    std::fs::remove_dir_all(work).expect("remove the archived dependency fixture directory");
}
