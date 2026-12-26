//! PLATFORM-SPECIFIC: the Native consumer imports two KLIBs whose producer manifest lists no
//! `depends` edge to the library that declares the signatures it references. kotlinc cannot write
//! that artifact, so the shared `tests/box_regressions` multimodule corpus cannot express it:
//! `MODULE: main(lib)` always records the edge. The libraries are the fixtures under
//! `tests/fixtures/klib_whole_program_link`, built by kotlinc-native; kotlinc-native is the oracle for the program.
//! The Kotlin/Wasm counterpart is in `tests/wasm_dependency_constructor_exports.rs`.

use std::path::PathBuf;

use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};

use crate::common;

/// The `owner` and `caller` archives of `directory`, built from its sources by the oldest
/// supported kotlinc-native, written to a scratch directory.
fn built_fixture(directory: &str) -> (PathBuf, PathBuf) {
    let archives = match directory {
        "klib_whole_program_link" => {
            crate::fixture_klib_native_support::native_whole_program_link()
        }
        _ => crate::fixture_klib_native_support::native_whole_program_inheritance(),
    };
    let directory = common::scratch_dir().expect("allocate a fixture KLIB directory");
    for (name, bytes) in &archives {
        std::fs::write(directory.join(format!("{name}.klib")), bytes)
            .expect("write a fixture KLIB");
    }
    (directory.join("owner.klib"), directory.join("caller.klib"))
}

#[test]
fn native_links_an_exact_owner_its_producer_manifest_does_not_list() {
    link_edgeless_fixture(
        "klib_whole_program_link",
        include_str!("fixtures/klib_whole_program_link/Main.kt"),
    );
}

/// The caller's initializer lambda references `ChildCounter.count`, a member the owner serializes
/// only on its declared supertype. The pair is compiled by kotlinc-native 2.4.21 and the caller's
/// manifest lists no edge to the owner; see
/// `tests/fixtures/klib_whole_program_inheritance/README.md`.
#[test]
fn native_links_an_inherited_member_through_the_linked_owner_class() {
    link_edgeless_fixture(
        "klib_whole_program_inheritance",
        include_str!("fixtures/klib_whole_program_inheritance/Main.kt"),
    );
}

fn link_edgeless_fixture(directory: &str, main: &str) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let (owner, caller) = built_fixture(directory);
    let caller_archive = krusty::klib::KlibArchive::open(&caller).expect("the caller archive");
    assert_eq!(
        caller_archive
            .manifest()
            .expect("the caller manifest")
            .depends(),
        ["stdlib"],
        "the caller's manifest lists no edge to the owner"
    );

    let expected = crate::native_klib_consumer_support::kotlinc_native_program_against(
        &[owner.as_path(), caller.as_path()],
        main,
    );
    assert_eq!(expected, "OK\n");

    let native_target = krusty_native::NativeTarget::host().expect("host Native target");
    let profile = krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    );
    let inputs = [
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(owner),
        KlibLibraryInput::dependency(caller),
    ];
    let (libraries, _imports) = krusty_native::NativeKlibInputs::open(
        &inputs,
        native_target,
        krusty_native::signature_link(profile),
    )
    .expect("open the program's libraries")
    .into_parts();
    let sources = [krusty::source::SourceInput::kotlin(main).with_file_stem("Main")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &sources,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(krusty::features::LangFeatures::from_environment(), "main"),
        &mut diags,
    );
    let backend = krusty_native::CraneliftBackend::new(native_target)
        .with_entry(krusty_native::Entry::Main)
        .verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Main".to_owned()], &backend, &mut diags);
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
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        native_target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(&image, "WholeProgramLink", &[], &[])
        .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    assert_eq!(output.stderr, Vec::<u8>::new());
}
