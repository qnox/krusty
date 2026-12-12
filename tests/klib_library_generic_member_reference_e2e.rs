//! PLATFORM-SPECIFIC: the Native consumer imports kotlinc-native's own KLIB of the library, whose
//! getter body passes an unbound reference to a protected member of its own generic class, written
//! on the star-projected class, to a cast to a function type (kotlinx.coroutines'
//! `BufferedChannel<*>::registerSelectForSend as RegistrationFunction`). A dependency's body
//! reference to a member of a generic class applies the class at the receiver's type arguments.
//! The portable program is
//! `tests/box_regressions/multimodule/starProjectedMemberReferenceCastToFunctionType.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/starProjectedMemberReferenceCastToFunctionType.kt");

/// `text` without its `// FILE:` line and the lines `skipped` names.
fn without_lines(text: &str, skipped: &[&str]) -> String {
    text.lines()
        .filter(|line| !line.starts_with("// FILE:") && !skipped.contains(line))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn a_library_body_star_projected_member_reference_runs_from_an_official_klib() {
    library_member_reference_runs(&[]);
}

/// Produce the program's library with `producer_arguments`, then compile and run its consumer
/// against the library's serialized bodies on Native.
fn library_member_reference_runs(producer_arguments: &[&str]) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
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
    let consumer = without_lines(consumer_module, &[]);
    common::expect_box_ok_with_stdlib(
        &format!("{producer}\n{consumer}"),
        "StarProjectedMemberReferenceOracle",
    );
    let work = common::scratch_dir().expect("allocate library member reference directory");
    let source = work.join("Library.kt");
    std::fs::write(&source, &producer).unwrap();
    let library = work.join("memberReference");
    common::kotlinc_native_library(&[&source], producer_arguments, &library);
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
    let output =
        common::native_backend::run_native_image(&image, "StarProjectedMemberReference", &[], &[])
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
