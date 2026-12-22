//! PLATFORM-SPECIFIC: the Native consumer imports an official KLIB, whose bodies the compiler
//! lowers itself. A library body constructs, compares and reads the property of an annotation class instance of
//! its own library. The portable programs are
//! `tests/box_regressions/multimodule/DependencyBodyReadsAnnotationProperty.kt` and
//! `DependencyBodyConstructsAnnotation.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/DependencyBodyReadsAnnotationProperty.kt");

const CONSTRUCTION: &str =
    include_str!("box_regressions/multimodule/DependencyBodyConstructsAnnotation.kt");

#[test]
fn a_library_body_constructs_and_compares_an_annotation_of_its_own_library() {
    run_library_program(CONSTRUCTION, "AnnotationConstruction");
}

#[test]
fn a_library_body_reads_the_property_of_an_annotation_of_its_own_library() {
    run_library_program(PROGRAM, "AnnotationPropertyRead");
}

fn run_library_program(program: &str, stem: &str) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    // The shared program is two modules: the producer library and the consumer that supplies
    // `box`. Its single-module form is the JVM oracle.
    let (library_module, consumer_module) = program
        .split_once("// MODULE: main(lib)\n")
        .expect("the shared program declares a consumer module");
    let producer = library_module.trim_start_matches("// MODULE: lib\n");
    let consumer = format!("package fixture\n{consumer_module}");
    common::expect_box_ok_with_stdlib(
        &format!("{producer}\n{consumer_module}"),
        &format!("{stem}Oracle"),
    );
    let work = common::scratch_dir().expect("allocate the producer directory");
    let source = work.join(format!("{stem}.kt"));
    std::fs::write(&source, format!("package fixture\n{producer}")).unwrap();
    let library = work.join("library");
    common::kotlinc_native_library(&[&source], &[], &library);
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let inputs = [krusty::source::SourceInput::kotlin(&consumer).with_file_stem("Consumer")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "consumer",
        ),
        &mut diags,
    );
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Consumer".to_owned()], &backend, &mut diags);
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
    let output = common::native_backend::run_native_image(&image, stem, &[], &[])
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
