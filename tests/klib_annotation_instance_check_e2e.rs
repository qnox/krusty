//! PLATFORM-SPECIFIC: a library built by kotlinc-native, whose annotation class no program code
//! constructs, is a published KLIB class with no emitted descriptor in the consumer's program.
//!
//! A library body asks whether a value is an instance of such an annotation class, as the Json
//! encoder does of a descriptor's annotations. The program is the shared
//! `multimodule/dependencyAnnotationInstanceCheck.kt` regression, which every lane runs from
//! krusty's own library; this leaf builds the library with kotlinc-native instead and runs the
//! consumer against the bodies it serialized.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/dependencyAnnotationInstanceCheck.kt");

/// The program's library and consumer sources, by file stem.
fn modules() -> [(String, String); 2] {
    let modules = krusty::conformance::split_modules(PROGRAM).expect("a two-module program");
    let [library, consumer] = modules.as_slice() else {
        panic!("the program declares a library and its consumer");
    };
    let only = |module: &krusty::conformance::ModuleBlock| {
        let [file] = module.files.as_slice() else {
            panic!("module {} declares one file", module.name);
        };
        file.clone()
    };
    [only(library), only(consumer)]
}

#[test]
fn dependency_annotation_class_instance_check_runs_against_a_kotlinc_library() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let [(library_stem, library), (consumer_stem, consumer)] = modules();
    let (library_file, consumer_file) =
        (format!("{library_stem}.kt"), format!("{consumer_stem}.kt"));
    assert_eq!(
        common::kotlinc_box_files_result(
            &[
                (library_file.as_str(), library.as_str()),
                (consumer_file.as_str(), consumer.as_str()),
            ],
            "MainKt",
        ),
        "OK",
        "unexpected kotlinc result"
    );

    let work = common::scratch_dir().expect("allocate suspend inline producer directory");
    let source = work.join(&library_file);
    std::fs::write(&source, &library).unwrap();
    let library = work.join("fixture");
    common::kotlinc_native_library(&[&source], &[], &library);

    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the suspend inline library's declarations");
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(&consumer).with_file_stem(&consumer_stem)],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::new(), "consumer"),
        &mut diags,
    );
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts = krusty::compiler::emit_analyzed(
        analysis,
        std::slice::from_ref(&consumer_stem),
        &backend,
        &mut diags,
    );
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let objects = artifacts
        .into_iter()
        .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output =
        common::native_backend::run_native_image(&image, "AnnotationCheckConsumer", &[], &[])
            .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME)
    );
    assert_eq!(output.stderr, Vec::<u8>::new());
    std::fs::remove_dir_all(work).unwrap();
}
