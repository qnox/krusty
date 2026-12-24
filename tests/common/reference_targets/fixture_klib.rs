//! A test-input KLIB built from its readable sources by a pinned Kotlin release, so no archive is
//! committed. The archive is the reference compiler's observation like any other: it is recorded
//! under the exact release it names and replayed, and the compiler starts only for sources it has
//! not seen. A fixture that must come from an older release than the harness's keeps that
//! release: the distribution is provisioned beside the harness's own.

use krusty::compilation_target::CompilationTarget;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

const KLIB: &str = "klib";

/// One producer at a time: provisioning a release's distribution and its standard library is a
/// download that two tests of the same release must not race.
static PRODUCERS: Mutex<()> = Mutex::new(());

/// The Kotlin/Wasm JS library `kotlinc-js -Xwasm` of Kotlin `release` produces from `sources`,
/// named `name`. Source paths inside the archive are relative to the scratch directory the files
/// are written to, so they are the file names given here.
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
        |work| {
            let archive = run_wasm_js_producer(release, name, sources, work)?;
            Some(BTreeMap::from([(KLIB.to_owned(), archive)]))
        },
    )
    .unwrap_or_else(|| panic!("the Kotlin {release} compiler is not provisioned for {name}"));
    files.remove(KLIB).expect("a recorded fixture KLIB")
}

fn run_wasm_js_producer(
    release: &str,
    name: &str,
    sources: &[(&str, &str)],
    work: &Path,
) -> Option<Vec<u8>> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let lib = crate::common::kotlinc_server::kotlinc_lib_for_release(release)?;
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(
        CompilationTarget::WasmJs,
        krusty::kotlin_version::KotlinVersion::parse(release).expect("a Kotlin release"),
    )
    .ok()?;
    for (file, text) in sources {
        std::fs::write(work.join(file), text).expect("write a fixture source");
    }
    let output = Command::new(lib.with_file_name("bin").join("kotlinc-js"))
        .current_dir(work)
        .args(["-Xwasm", "-Xwasm-target=wasm-js", "-Xir-produce-klib-file"])
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(work)
        .arg("-libraries")
        .arg(stdlib)
        .args(sources.iter().map(|(file, _)| work.join(file)))
        .output()
        .expect("run kotlinc-js");
    assert!(
        output.status.success(),
        "Kotlin {release} could not build the fixture {name}:\n{}",
        crate::reference_invocation_support::reference_stderr(&output.stderr)
    );
    Some(std::fs::read(work.join(format!("{name}.klib"))).expect("the produced KLIB"))
}
