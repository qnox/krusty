//! A test-input KLIB built from its readable sources by a pinned Kotlin release, so no archive is
//! committed. The producer is `krusty_test_support::fixture_klib`, shared with the library's own
//! unit tests; here its archive is the reference compiler's observation like any other: recorded
//! under the exact release it names and replayed, so the compiler starts only for sources it has
//! not seen. A fixture that must come from an older release than the harness's keeps that release:
//! the distribution is provisioned beside the harness's own.

use krusty::compilation_target::CompilationTarget;
use krusty_test_support::fixture_klib;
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
