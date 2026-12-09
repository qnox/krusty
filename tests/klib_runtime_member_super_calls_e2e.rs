//! PLATFORM-SPECIFIC: the Native consumer imports kotlinc-native's own KLIB of the library. Its
//! classes call members they inherit from runtime classes through `super`, also through a library
//! exception class (`CancellationException`) that inherits them; the consumer calls the overrides.
//! The portable program is `tests/box_regressions/multimodule/dependencySuperCallsOfRuntimeMembers.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/dependencySuperCallsOfRuntimeMembers.kt");

/// `text` without its `// FILE:` line and the lines `skipped` names.
fn without_lines(text: &str, skipped: &[&str]) -> String {
    text.lines()
        .filter(|line| !line.starts_with("// FILE:") && !skipped.contains(line))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn a_library_super_call_of_an_inherited_runtime_member_runs_from_an_official_klib() {
    let Some(_) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    // The shared program is two modules: the producer library and the consumer that supplies
    // `box`. Its single-file form is the JVM oracle.
    let (library_module, consumer_module) = PROGRAM
        .split_once("// MODULE: main(lib)\n")
        .expect("the shared program declares a consumer module");
    let (_, producer) = library_module
        .split_once("// MODULE: lib\n")
        .expect("the shared program declares a library module");
    let producer = without_lines(producer, &[]);
    let consumer = without_lines(consumer_module, &["import fixture.*"]);
    common::expect_box_ok_with_stdlib(
        &format!("{producer}\n{consumer}"),
        "RuntimeMemberSuperCallsOracle",
    );
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the caller requires an official Native distribution");
    let work = common::scratch_dir().expect("allocate runtime-member super-call directory");
    let source = work.join("Library.kt");
    std::fs::write(&source, &producer).unwrap();
    let library = work.join("runtimeSuperCalls");
    common::kotlinc_native_library(&[&source], &[], &library);
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let consumer = format!("package fixture\n{consumer}");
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
    let output =
        common::native_backend::run_native_image(&image, "RuntimeMemberSuperCalls", &[], &[])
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
