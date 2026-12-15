//! A library class of secondary constructors only, private to its file.
//!
//! The library is a real Native KLIB, so the constructor is lowered from its serialized IR, where
//! each constructor that leaves the class delegates to the superclass and runs its initializers.

use super::common;
use krusty::diag::{DiagSink, Severity};
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};
use krusty::source::SourceInput;

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/dependencyPrivateSecondaryOnlyConstructors.kt");

#[test]
fn a_private_class_of_secondary_constructors_only_is_lowered() {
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
            "fixture.secondaryonly.MainKt",
            &[reference_library],
        ),
        "OK"
    );
    let work = common::scratch_dir().expect("producer directory");
    let source = work.join("Producer.kt");
    std::fs::write(&source, producer).unwrap();
    let library = work.join("producer");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(source)
        .output()
        .expect("run the Native KLIB producer");
    assert!(
        output.status.success(),
        "Native KLIB producer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
    let output = common::native_backend::run_native_image(
        &image,
        "PrivateSecondaryOnlyConstructors",
        &[],
        &[],
    )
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
