//! Shared storage and toolchain discovery for recorded reference-compiler observations.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use krusty::compilation_target::CompilationTarget;

use super::common::byte_dump::{self, fingerprint_parts};

/// Read the recording for this source set, or produce and record it with `live`.
pub(crate) fn recorded(
    target: CompilationTarget,
    kind: &str,
    sources: &[(&str, &str)],
    args: &[String],
    live: impl FnOnce(&Path) -> Option<BTreeMap<String, Vec<u8>>>,
) -> Option<BTreeMap<String, Vec<u8>>> {
    let fingerprint = fingerprint(target, kind, sources, args);
    let slot = format!("reference-{kind}-{target:?}-{fingerprint:032x}");
    if let Some(files) = byte_dump::load_shared_files(&slot, fingerprint) {
        return Some(files);
    }
    let work = super::common::scratch_dir().expect("cannot allocate a reference-compiler fixture");
    let answer = {
        // A live kotlinc-native reference is a whole JVM plus the native linker. Test threads
        // outnumber the cores they may use, so without a bound a cold cache starts one per thread
        // and the runner runs out of memory. Only Native is charged: the JVM, JS and Wasm
        // references are far lighter and must not queue behind native compiles.
        let _permit = (target == CompilationTarget::Native).then(|| {
            krusty_test_support::live_reference::acquire_live_reference(
                &slot,
                super::common::server_pool::server_pool_cap(),
            )
        });
        live(&work)
    };
    let _ = std::fs::remove_dir_all(&work);
    let answer = answer?;
    byte_dump::store_shared_files(&slot, fingerprint, &answer);
    Some(answer)
}

fn fingerprint(
    target: CompilationTarget,
    kind: &str,
    sources: &[(&str, &str)],
    args: &[String],
) -> u128 {
    let mut blob = Vec::new();
    let mut field = |bytes: &[u8]| {
        blob.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        blob.extend_from_slice(bytes);
    };
    field(format!("{target:?}").as_bytes());
    field(kind.as_bytes());
    for (name, text) in sources {
        field(name.as_bytes());
        field(text.as_bytes());
    }
    for argument in args {
        field(argument.as_bytes());
    }
    fingerprint_parts(&[&blob])
}

/// How long a recorded program may run: `KRUSTY_REFERENCE_PROGRAM_TIMEOUT_MS`, five minutes by
/// default. A program that outlives it holds a live reference permit, so it is killed and fails.
fn program_deadline() -> Duration {
    Duration::from_millis(super::common::timeout_ms_from(
        "KRUSTY_REFERENCE_PROGRAM_TIMEOUT_MS",
        std::env::var("KRUSTY_REFERENCE_PROGRAM_TIMEOUT_MS")
            .ok()
            .as_deref(),
        300_000,
    ))
}

/// Run a reference program to completion within the program deadline: a kotlinc-native
/// executable, or Node.js over a Kotlin/Wasm program.
pub(crate) fn run_program_bounded(program: Command) -> Output {
    run_bounded(program, program_deadline())
}

fn run_bounded(mut command: Command, deadline: Duration) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the reference program");
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait for the reference program") {
            break status;
        }
        if started.elapsed() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the reference program did not finish within {deadline:?} and was killed");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: stdout.join().expect("stdout reader"),
        stderr: stderr.join().expect("stderr reader"),
    }
}

/// The Kotlin/Native distribution root, when provisioned.
pub(crate) fn kotlin_native_root() -> Option<PathBuf> {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    if root.is_none() && std::env::var_os("KRUSTY_REQUIRE_KOTLIN_NATIVE").is_some() {
        panic!("KRUSTY_REQUIRE_KOTLIN_NATIVE is set but KRUSTY_KOTLIN_NATIVE is not");
    }
    root
}

/// How the kotlinc-native oracles build a program: a debug binary against the distribution's
/// prebuilt static caches, the configuration Kotlin's own Native box tests and Gradle's debug
/// binaries use. Without the caches every program recompiles the reachable stdlib and the runtime
/// bitcode through LLVM's optimization pipeline, about three quarters of each case's oracle time.
pub(crate) fn kotlin_native_program_arguments(root: &Path) -> Vec<OsString> {
    let caches = krusty::toolchain::kotlin_native_debug_static_caches(root)
        .expect("the kotlinc-native oracle runs on a Kotlin/Native host");
    assert!(
        caches.is_dir(),
        "the Kotlin/Native distribution has no debug static caches at {}",
        caches.display()
    );
    let mut directory = OsString::from("-Xcache-directory=");
    directory.push(caches);
    vec![OsString::from("-g"), directory]
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_program_that_outlives_its_deadline_is_killed() {
        let mut command = Command::new("sleep");
        command.arg("30");
        let message = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_bounded(command, Duration::from_millis(100))
        }))
        .expect_err("the sleeping program is killed");
        assert_eq!(
            message.downcast_ref::<String>().expect("panic message"),
            "the reference program did not finish within 100ms and was killed"
        );
    }

    #[test]
    fn a_finished_program_returns_its_output() {
        let mut command = Command::new("echo");
        command.arg("done");
        let run = run_bounded(command, Duration::from_secs(30));
        assert!(run.status.success());
        assert_eq!(run.stdout, b"done\n");
    }

    #[test]
    fn the_program_deadline_defaults_to_five_minutes() {
        assert_eq!(program_deadline(), Duration::from_secs(5 * 60));
    }
}
