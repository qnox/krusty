//! A test-input KLIB built from its readable sources by a pinned Kotlin release, so no archive is
//! committed. The producer is `krusty_test_support::fixture_klib`, shared with the library's own
//! unit tests; here its archive is the reference compiler's observation like any other: recorded
//! under the exact release it names and replayed, so the compiler starts only for sources it has
//! not seen. A fixture that must come from an older release than the harness's keeps that release:
//! the distribution is provisioned beside the harness's own.

use krusty::compilation_target::CompilationTarget;
use krusty_test_support::fixture_klib::{self, Depends, ProgramLibrary};
use std::collections::BTreeMap;

const KLIB: &str = "klib";

fn compiler_and_stdlib(release: &str) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let lib = crate::common::kotlinc_server::kotlinc_lib_for_release(release)?;
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(
        CompilationTarget::WasmJs,
        krusty::kotlin_version::KotlinVersion::parse(release).expect("a Kotlin release"),
    )
    .ok()?;
    Some((lib, stdlib))
}

/// The Kotlin/Wasm JS library `kotlinc-js -Xwasm` of Kotlin `release` produces from `sources`,
/// named `name`. Source paths inside the archive are the file names given here.
pub fn wasm_js_klib(release: &str, name: &str, sources: &[(&str, &str)]) -> Vec<u8> {
    let args = vec![
        format!("-Xfixture-release={release}"),
        format!("-ir-output-name={name}"),
    ];
    let mut files = crate::reference_recording_support::recorded(
        CompilationTarget::WasmJs,
        "fixture-klib",
        sources,
        &args,
        |_| {
            let (lib, stdlib) = compiler_and_stdlib(release)?;
            let archive = fixture_klib::wasm_js_library(&lib, &stdlib, name, sources)
                .unwrap_or_else(|error| panic!("Kotlin {release} fixture {name}: {error}"));
            Some(BTreeMap::from([(KLIB.to_owned(), archive)]))
        },
    )
    .unwrap_or_else(|| panic!("the Kotlin {release} compiler is not provisioned for {name}"));
    files.remove(KLIB).expect("a recorded fixture KLIB")
}

/// The archives of `libraries`, built in order by Kotlin `release` (see
/// [`fixture_klib::wasm_js_program`]), by their `archive` name.
pub fn wasm_js_program_klibs(
    release: &str,
    libraries: &[ProgramLibrary<'_>],
) -> BTreeMap<String, Vec<u8>> {
    let mut sources = Vec::new();
    let mut args = vec![format!("-Xfixture-release={release}")];
    for library in libraries {
        args.push(format!(
            "{}:{}:{}:{}",
            library.archive,
            library.module,
            library.compiled_against.join(","),
            match library.depends {
                Depends::Written => "written".to_owned(),
                Depends::Dropped => "dropped".to_owned(),
                Depends::Only(names) => format!("only={}", names.join(",")),
            }
        ));
        for (file, text) in library.sources {
            sources.push((format!("{}/{file}", library.archive), *text));
        }
    }
    let keyed = sources
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect::<Vec<_>>();
    crate::reference_recording_support::recorded(
        CompilationTarget::WasmJs,
        "fixture-klib-program",
        &keyed,
        &args,
        |_| {
            let (lib, stdlib) = compiler_and_stdlib(release)?;
            Some(
                fixture_klib::wasm_js_program(&lib, &stdlib, libraries)
                    .unwrap_or_else(|error| panic!("Kotlin {release} fixture: {error}")),
            )
        },
    )
    .unwrap_or_else(|| panic!("the Kotlin {release} compiler is not provisioned"))
}

/// The `owner` and `caller` archives of `tests/fixtures/klib_whole_program_link`.
pub fn wasm_whole_program_link() -> BTreeMap<String, Vec<u8>> {
    wasm_js_program_klibs(
        &fixture_klib::whole_program_release(),
        &fixture_klib::whole_program_link_libraries(),
    )
}

/// The four archives of `tests/fixtures/klib_whole_program_inheritance`.
pub fn wasm_whole_program_inheritance() -> BTreeMap<String, Vec<u8>> {
    wasm_js_program_klibs(
        &fixture_klib::whole_program_release(),
        &fixture_klib::whole_program_inheritance_libraries(),
    )
}

/// Write `archives` as `<name>.klib` files in a new scratch directory and return it.
pub fn write_archives(archives: &BTreeMap<String, Vec<u8>>) -> std::path::PathBuf {
    let directory = crate::common::scratch_dir().expect("allocate a fixture KLIB directory");
    for (name, bytes) in archives {
        std::fs::write(directory.join(format!("{name}.klib")), bytes)
            .expect("write a fixture KLIB");
    }
    directory
}
