//! PLATFORM-SPECIFIC: the Native consumer imports a KLIB that kotlinc-native 2.2.21 produced
//! (`tests/fixtures/klib_private_member/Holder.kt`, built at test time; no archive is committed). That
//! compiler serializes a class's private inline member under a public identity, as kotlinx
//! serialization 1.9.0's `StreamingJsonEncoder.composerAs` is, so the consumer lowers the
//! library's own calls of a member no provider publishes. The portable program is
//! `tests/box_regressions/libraryPrivateInlineMember.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str = include_str!("box_regressions/libraryPrivateInlineMember.kt");

#[test]
fn a_library_private_inline_member_is_emitted_with_the_class_that_calls_it() {
    let Some(_) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let modules = krusty::conformance::split_modules(PROGRAM).expect("the shared two modules");
    let [library_module, consumer_module] = modules.as_slice() else {
        panic!("the library and its consumer")
    };
    let [(_, producer)] = library_module.files.as_slice() else {
        panic!("one library file")
    };
    let [(_, consumer)] = consumer_module.files.as_slice() else {
        panic!("one consumer file")
    };
    assert!(
        producer.contains(include_str!("fixtures/klib_private_member/Holder.kt").trim_end()),
        "the fixture KLIB is built from the shared program's library module"
    );
    common::expect_box_ok_against_ref("LibraryPrivateInlineMember", producer, consumer);
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the caller requires an official Native distribution");
    // kotlinc-native 2.2.21 is the release that serializes a class's private inline member under
    // a public identity, so the library is built by that release, not by the harness's.
    let library = crate::fixture_klib_native_support::native_library_klib(
        "2.2.21",
        "holder",
        &[],
        &[(
            "Holder.kt",
            include_str!("fixtures/klib_private_member/Holder.kt"),
        )],
    );
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let inputs = [krusty::source::SourceInput::kotlin(consumer).with_file_stem("Consumer")];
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
        common::native_backend::run_native_image(&image, "LibraryPrivateInlineMember", &[], &[])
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
}
