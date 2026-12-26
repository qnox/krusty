//! Test-input KLIBs built from their readable sources by a pinned Kotlin release.
//!
//! This is the one producer: it knows a kotlinc distribution's `lib/` directory and a standard
//! library KLIB as plain paths and passes only paths and bytes across its border, so both the
//! integration tests (which record the result under the shared reference archive) and the
//! library's own unit tests (which cache it by content under `target/cache`) use it without a
//! second copy of krusty's types.

use crate::live_reference;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// One producer at a time: provisioning a release's distribution is a download that two tests of
/// the same release must not race.
static PRODUCERS: Mutex<()> = Mutex::new(());

/// Where cached fixture archives are kept: `fixture-klibs` under `KRUSTY_DEPS_CACHE` when it is
/// set (CI restores and saves that directory between runs, so a fixture is compiled once and not
/// in every job), else under the workspace's `target/cache`.
fn fixture_cache() -> PathBuf {
    match std::env::var_os("KRUSTY_DEPS_CACHE") {
        Some(root) if !root.is_empty() => PathBuf::from(root).join("fixture-klibs"),
        _ => workspace().join("target/cache/fixture-klibs"),
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The `lib/` directory of Kotlin `release`'s compiler distribution, provisioned under
/// `target/cache/kotlinc/<release>` by `scripts/provision-kotlinc.sh`, the one writer of that
/// cache. `None` when it cannot be provisioned.
pub fn kotlinc_lib(release: &str) -> Option<PathBuf> {
    let destination = workspace().join("target/cache/kotlinc").join(release);
    let output = Command::new(workspace().join("scripts/provision-kotlinc.sh"))
        .arg(release)
        .arg(&destination)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| destination.join("kotlinc/lib"))
}

/// The Kotlin/Wasm JS library `kotlinc-js -Xwasm` of the distribution at `lib` produces from
/// `sources` (file name, text), named `name`. Source paths inside the archive are the file names.
pub fn wasm_js_library(
    lib: &Path,
    stdlib: &Path,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("library");
    for (file, text) in sources {
        std::fs::write(work.join(file), text).map_err(|error| error.to_string())?;
    }
    let mut command = Command::new(lib.with_file_name("bin").join("kotlinc-js"));
    command
        .current_dir(&work)
        .args(["-Xwasm", "-Xwasm-target=wasm-js", "-Xir-produce-klib-file"])
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(&work)
        .arg("-libraries")
        .arg(stdlib)
        .args(sources.iter().map(|(file, _)| work.join(file)));
    let output = live_reference::run_reference(
        &mut command,
        "fixture-kotlinc-js",
        live_reference::Weight::Light,
    )
    .map_err(|error| format!("run kotlinc-js: {error}"))?;
    let result = if output.status.success() {
        std::fs::read(work.join(format!("{name}.klib"))).map_err(|error| error.to_string())
    } else {
        Err(format!(
            "kotlinc-js could not build {name}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// [`wasm_js_library`] kept under the fixture cache, named by a hash of the release,
/// the library name and its sources, for a caller with no recording of its own (the library's
/// unit tests). The compiler starts once per distinct input.
pub fn cached_wasm_js_library(
    release: &str,
    stdlib: &Path,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let mut identity = format!(
        "library;release={release};stdlib={};name={name}",
        stdlib.display()
    );
    for (file, text) in sources {
        identity.push_str(&format!("|{file}={text}"));
    }
    let directory = fixture_cache();
    let cached = directory.join(format!("{:016x}.klib", fnv1a(identity.as_bytes())));
    if let Ok(bytes) = std::fs::read(&cached) {
        return Ok(bytes);
    }
    let lib = kotlinc_lib(release)
        .ok_or_else(|| format!("the Kotlin {release} distribution is not provisioned"))?;
    let bytes = wasm_js_library(&lib, stdlib, name, sources)?;
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let staging = scratch("publish").join("library.klib");
    std::fs::write(&staging, &bytes).map_err(|error| error.to_string())?;
    // A concurrent process publishing the same inputs wins the rename; either file is the same.
    if std::fs::rename(&staging, &cached).is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    Ok(bytes)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn scratch(kind: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "krusty-fixture-klib-{kind}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create a fixture scratch directory");
    path
}
