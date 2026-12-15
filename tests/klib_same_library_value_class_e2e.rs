//! PLATFORM-SPECIFIC: the Native consumer imports an official KLIB whose bodies use value classes
//! private to their file. The portable program is `tests/box_regressions/sameLibraryValueClass.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const LIBRARY: &str = include_str!("box_regressions/sameLibraryValueClass.kt");

const CONSUMER: &str = "\
fun box(): String {
    if (grow(4) != 8) return \"grow\"
    if (negate(3) != -3) return \"negate\"
    if (hold(2, 5) != 7) return \"hold\"
    if (name(\"k\") != \"label k\") return \"name\"
    if (positive(5) != 5) return \"positive\"
    if (positive(-5) != -1) return \"init skipped\"
    if (!same(6)) return \"same\"
    if (text(9) != \"Meters(amount=9)\") return \"text\"
    val cursor = Cursor(10)
    if (cursor.advance() != 30) return \"cursor\"
    if (cursor.advance() != 50) return \"cursor again\"
    return \"OK\"
}
";

#[test]
fn private_value_classes_lower_in_library_bodies() {
    let Some(_) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let consumer = format!("package fixture\n{CONSUMER}");
    // `OPTIONAL_JVM_INLINE_ANNOTATION` is `@JvmInline` for the JVM oracle and absent for Native.
    common::expect_box_ok_with_stdlib(
        &LIBRARY.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        "SameLibraryValueClassOracle",
    );
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the caller requires an official Native distribution");
    let work = common::scratch_dir().expect("allocate value-class producer directory");
    let source = work.join("ValueClass.kt");
    // The shared program's `box` is the single-module oracle. The producer library exports
    // functions; this consumer supplies the entry.
    let native_library = LIBRARY.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "");
    let producer = native_library
        .split_once("\nfun box():")
        .expect("the shared program declares box")
        .0;
    std::fs::write(&source, producer).unwrap();
    let library = work.join("values");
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
    let output =
        common::native_backend::run_native_image(&image, "SameLibraryValueClass", &[], &[])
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
