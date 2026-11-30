//! PLATFORM-SPECIFIC: the Native consumer imports a KLIB the official kotlinc-native produced, so
//! the consumer lowers the library's own function bodies from that KLIB. Each library is the
//! producer part of a portable program in `tests/box_regressions/`, whose own `box` is the
//! single-module oracle on every lane.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

/// Build the part of `program` before its `box` with the official compiler as a KLIB, then run
/// `consumer` against it on Native and require `OK`.
fn consumed_library_answers_ok(program: &str, consumer: &str, name: &str) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    common::expect_box_ok_with_stdlib(program, &format!("{name}Oracle"));
    let consumer = format!("package fixture\n{consumer}");
    let work = common::scratch_dir().expect("allocate library producer directory");
    let source = work.join("Library.kt");
    let producer = program
        .split_once("\nfun box():")
        .expect("the shared program declares box")
        .0;
    std::fs::write(&source, producer).unwrap();
    let library = work.join("library");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run exact Native KLIB producer");
    assert!(
        output.status.success(),
        "producer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
        .filter_map(|(file, bytes)| file.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(&image, name, &[], &[])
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

#[test]
fn a_library_object_with_a_superclass_names_the_declarations_its_overrides_implement() {
    consumed_library_answers_ok(
        include_str!("box_regressions/libraryObjectOverridesThroughSealedSuperclass.kt"),
        "fun box(): String {
    if (pointName() != \"pointsides=0\") return \"FAIL: \" + pointName()
    return \"OK\"
}
",
        "LibraryObjectOverridesThroughSealedSuperclass",
    );
}
