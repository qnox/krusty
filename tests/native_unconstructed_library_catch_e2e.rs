//! A `catch` in a library body that names a library exception nothing constructs.
//!
//! The library is a real Native KLIB, so the body is lowered from its serialized IR and the clause
//! names a class the program never emits. Such a clause matches no exception, as under kotlinc.

use super::common;
use krusty::diag::{DiagSink, Severity};
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};
use krusty::source::SourceInput;

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/catchOfUnconstructedLibraryObject.kt");

#[test]
fn a_catch_of_a_library_object_nothing_constructs_matches_nothing() {
    let Some(target) = krusty_native::NativeTarget::host() else {
        return;
    };
    if !krusty_native::can_link(target) {
        return;
    }
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let root = std::path::PathBuf::from(root);
    let (producer, consumer) = PROGRAM
        .split_once("// MODULE: main(lib)")
        .expect("the whole program has its library boundary");
    let reference_library =
        common::kotlinc_library(producer).expect("reference toolchain required");
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[("Main.kt", consumer)],
            "MainKt",
            &[reference_library],
        ),
        "OK"
    );
    let work = common::scratch_dir().expect("producer directory");
    let source = work.join("Guarded.kt");
    std::fs::write(&source, producer).unwrap();
    let library = work.join("guarded");
    common::kotlinc_native_library(&[&source], &[], &library);
    let (libraries, imports) = krusty_native::NativeKlibInputs::open(
        &[
            KlibLibraryInput::dependency(library),
            KlibLibraryInput::platform_stdlib(
                root.join("klib/common/stdlib"),
                KlibStdlibSemantics::Native,
            ),
        ],
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
    )
    .expect("read the producer and stdlib KLIBs")
    .into_parts();
    let inputs = [SourceInput::kotlin(consumer).with_file_stem("Main")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::new(), "consumer"),
        &mut diags,
    );
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program_with_libraries(&objects, &imports, target).unwrap();
    let output =
        common::native_backend::run_native_image(&image, "UnconstructedLibraryCatch", &[], &[])
            .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME).as_bytes()
    );
}
