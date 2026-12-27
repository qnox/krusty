use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// The command that executes a fixture once to settle it: no inherited environment, so a stub
/// that reacts to `GITHUB_OUTPUT` or similar cannot write into the surrounding run, the fixture's
/// own directory as its working directory, and its own process group so the whole group can be
/// killed.
#[cfg(unix)]
fn probe_command(path: &Path) -> Command {
    use std::os::unix::process::CommandExt;
    let mut probe = Command::new(path);
    probe
        .env_clear()
        .current_dir(path.parent().expect("a fixture has a directory"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0);
    probe
}

/// Make `path`, a script this test just wrote, executable and safe to run.
///
/// A parallel test's `fork` can inherit the writable descriptor `fs::write` still has open and
/// keep it until its own `exec`, so executing the new file in that window fails with `ETXTBSY`
/// ("text file busy"). The probe below executes the file until that stops: once it has run, every
/// process that inherited the descriptor has exec'd and no new one can inherit a closed one. The
/// probe's whole process group is killed at once, so a fixture's own children do not outlive it.
#[cfg(unix)]
fn make_executable(path: &Path) {
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("make fixture executable");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match probe_command(path).spawn() {
            Ok(mut probe) => {
                let group = i32::try_from(probe.id()).expect("a process id fits i32");
                // SAFETY: `kill` with a negative pid signals the probe's own process group.
                unsafe {
                    libc::kill(-group, libc::SIGKILL);
                }
                let _ = probe.wait();
                return;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => panic!("execute fixture {}: {error}", path.display()),
        }
    }
}

#[cfg(unix)]
#[test]
fn a_settling_probe_runs_in_a_clean_environment_in_the_fixtures_directory() {
    let temp = std::env::temp_dir().join(format!(
        "krusty-executable-fixture-probe-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp).expect("create the fixture directory");
    let script = temp.join("fixture");
    fs::write(&script, "#!/bin/sh\n{ env; pwd; } >seen.txt\n").expect("write the fixture");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod the fixture");
    // Retry like the helper: another test's fork may still hold the descriptor.
    let status = loop {
        match probe_command(&script)
            .stdout(std::process::Stdio::null())
            .status()
        {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => break other.expect("run the probe"),
        }
    };
    assert!(status.success());
    let seen = fs::read_to_string(temp.join("seen.txt")).expect("the probe records what it saw");
    let canonical = fs::canonicalize(&temp).expect("canonical fixture directory");
    let lines = seen.lines().collect::<Vec<_>>();
    assert!(
        lines.iter().all(|line| line.starts_with('/')
            || line.starts_with("PWD=")
            || line.starts_with("SHLVL=")
            || line.starts_with("_=")
            || line.starts_with("OLDPWD=")),
        "the probe inherited the environment: {seen}"
    );
    assert_eq!(
        lines.last().map(PathBuf::from),
        Some(canonical),
        "the probe ran in the fixture's directory"
    );
    fs::remove_dir_all(temp).expect("remove the fixture directory");
}

#[cfg(unix)]
#[test]
fn a_fixture_is_executable_once_its_concurrent_writers_close() {
    let temp = std::env::temp_dir().join(format!(
        "krusty-executable-fixture-busy-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp).expect("create the fixture directory");
    let script = temp.join("fixture");
    fs::write(&script, "#!/bin/sh\nexit 0\n").expect("write the fixture");
    // A descriptor opened for writing, as a forked child holds one before its exec.
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(&script)
        .expect("hold the fixture open for writing");
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(writer);
    });
    let started = std::time::Instant::now();
    make_executable(&script);
    let waited = started.elapsed();
    release.join().expect("the writer is released");
    assert!(
        waited >= std::time::Duration::from_millis(250),
        "the fixture was reported executable while a writer still held it"
    );
    let status = Command::new(&script)
        .status()
        .expect("run the settled fixture");
    assert_eq!(status.code(), Some(0));
    fs::remove_dir_all(temp).expect("remove the fixture directory");
}

fn without_phase_timing(stderr: &str) -> String {
    let mut kept = String::new();
    for line in stderr.lines() {
        if line.contains(": phase") {
            continue;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

#[test]
fn canonical_gate_defaults_bound_ordinary_and_single_process_suites() {
    let defaults = PathBuf::from(krusty::toolchain::checkout_root())
        .join("scripts")
        .join("test-gate-defaults.sh");
    let output = Command::new("bash")
        .args([
            "-c",
            "unset KRUSTY_TEST_TIMEOUT_SECONDS KRUSTY_CONFORMANCE_TIMEOUT_SECONDS KRUSTY_E2E_TIMEOUT_SECONDS KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS KRUSTY_CLI_REFERENCE_TIMEOUT_SECONDS KRUSTY_CONFORMANCE_SHARDS KRUSTY_SCORED_CONFORMANCE_SHARDS KRUSTY_SCORED_CONFORMANCE_TIMEOUT_SECONDS; source \"$1\"; if [ -n \"${KRUSTY_CONFORMANCE_SHARDS+set}\" ] || [ -n \"${KRUSTY_SCORED_CONFORMANCE_SHARDS+set}\" ] || [ -n \"${KRUSTY_SCORED_CONFORMANCE_TIMEOUT_SECONDS+set}\" ]; then echo 'conformance shard settings must stay retired' >&2; exit 1; fi; printf '%s\\n' \"$KRUSTY_TEST_TIMEOUT_SECONDS\" \"$KRUSTY_CONFORMANCE_TIMEOUT_SECONDS\" \"$KRUSTY_E2E_TIMEOUT_SECONDS\" \"$KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS\" \"$KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS\" \"$KRUSTY_CLI_REFERENCE_TIMEOUT_SECONDS\"",
            "gate-default-test",
        ])
        .arg(defaults)
        .output()
        .expect("read canonical gate defaults");
    assert!(
        output.status.success(),
        "gate defaults failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let values = String::from_utf8(output.stdout)
        .expect("gate defaults are UTF-8")
        .lines()
        .map(|value| value.parse::<u64>().expect("numeric gate default"))
        .collect::<Vec<_>>();
    assert_eq!(values, [120, 120, 3600, 600, 600, 1800]);
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_runner_enforces_its_configured_deadline() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let runner = root.join("scripts").join("conformance-run.sh");
    let temp = std::env::temp_dir().join(format!(
        "krusty-conformance-run-deadline-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp).expect("create conformance deadline test directory");
    let binary = temp.join("conformance-bin");
    fs::write(&binary, "#!/usr/bin/env bash\nsleep 10\n")
        .expect("write delayed conformance fixture");
    make_executable(&binary);

    let started = std::time::Instant::now();
    let output = Command::new("bash")
        .arg(runner)
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "1")
        // The retired scored-only deadline must not lengthen the canonical one.
        .env("KRUSTY_SCORED_CONFORMANCE_TIMEOUT_SECONDS", "300")
        .output()
        .expect("run delayed conformance fixture");
    let elapsed = started.elapsed();

    assert_eq!(output.status.code(), Some(124));
    assert_eq!(output.stdout, b"");
    assert_eq!(
        without_phase_timing(&String::from_utf8(output.stderr).expect("deadline stderr is UTF-8")),
        "conformance-run: timed out after 1s: Kotlin 2.4.10\n"
    );
    assert!(elapsed.as_secs() < 5, "deadline took {elapsed:?}");
    fs::remove_dir_all(temp).expect("remove conformance deadline test directory");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_runner_preserves_the_report_contract() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let runner = root.join("scripts").join("conformance-run.sh");
    let temp = std::env::temp_dir().join(format!(
        "krusty-conformance-run-report-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp).expect("create conformance report test directory");
    let binary = temp.join("conformance-bin");
    fs::write(
        &binary,
        "#!/usr/bin/env bash\nprintf '%s|%s|%s|%s|%s\\n' \"$KRUSTY_LANGUAGE_VERSION\" \"$KRUSTY_KOTLINC\" \"$KRUSTY_KOTLIN_BOX_DIR\" \"$1\" \"$2\" >&2\nprintf '62.5 5 8\\n' >\"$KRUSTY_CONFORMANCE_REPORT\"\nprintf '25.0 1 4\\n' >\"$KRUSTY_JVM_BYTE_REPORT\"\n",
    )
    .expect("write reporting conformance fixture");
    make_executable(&binary);

    let output = Command::new("bash")
        .arg(runner)
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/reference-kotlinc")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .output()
        .expect("run reporting conformance fixture");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"62.5 5 8\n");
    let stderr = String::from_utf8(output.stderr).expect("report stderr is UTF-8");
    assert_eq!(
        without_phase_timing(&stderr),
        format!(
            "2.4.10|/bin/reference-kotlinc|{}|kotlin_codegen_box_conformance|--nocapture\n\
             conformance-run: Kotlin 2.4.10 JVM byte equality (matched/total .class bytes): 25.0 1 4\n",
            temp.display(),
        )
    );
    fs::remove_dir_all(temp).expect("remove conformance report test directory");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_runner_preserves_reports_from_a_failing_process() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let runner = root.join("scripts").join("conformance-run.sh");
    let temp = std::env::temp_dir().join(format!(
        "krusty-conformance-run-failing-process-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp).expect("create failing-process test directory");
    let binary = temp.join("conformance-bin");
    fs::write(
        &binary,
        "#!/usr/bin/env bash\nprintf 'fixture failed after writing reports\\n' >&2\nprintf '50.0 1 2\\n' >\"$KRUSTY_CONFORMANCE_REPORT\"\nprintf '10.0 1 10\\n' >\"$KRUSTY_JVM_BYTE_REPORT\"\nexit 101\n",
    )
    .expect("write failing-process conformance fixture");
    make_executable(&binary);

    let output = Command::new("bash")
        .arg(runner)
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/reference-kotlinc")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .output()
        .expect("run failing-process conformance fixture");

    assert_eq!(output.status.code(), Some(101));
    assert_eq!(output.stdout, b"50.0 1 2\n");
    let stderr = String::from_utf8(output.stderr).expect("failing-process stderr is UTF-8");
    assert_eq!(
        without_phase_timing(&stderr),
        "fixture failed after writing reports\n\
         conformance-run: Kotlin 2.4.10 JVM byte equality (matched/total .class bytes): 10.0 1 10\n"
    );
    fs::remove_dir_all(temp).expect("remove failing-process test directory");
}

fn target_hygiene(function: &str, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let helper = PathBuf::from(krusty::toolchain::checkout_root())
        .join("scripts")
        .join("target-hygiene.sh");
    let mut command = Command::new("bash");
    command
        .args([
            "-c",
            "source \"$1\"; fn=\"$2\"; shift 2; \"$fn\" \"$@\"",
            "target-hygiene-test",
        ])
        .arg(helper)
        .arg(function)
        .args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("run target hygiene helper")
}

#[test]
fn target_hygiene_rejects_a_profile_name_used_as_the_target_dir() {
    // `gate` is a Cargo *profile*. `--target-dir target/gate` / `CARGO_TARGET_DIR=target/gate` builds
    // the dev profile into `target/gate/debug`, which nothing ever reuses or cleans.
    for bad in ["target/gate", "/abs/target/gate/", "target/gate-trace"] {
        let output = target_hygiene("target_hygiene_reject_profile_dir", &[bad], &[]);
        assert_eq!(output.status.code(), Some(2), "{bad} must be rejected");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("--profile gate"),
            "hint missing for {bad}: {stderr}"
        );
    }
    for good in [
        "target",
        "/abs/target",
        "target/kt-2.4.10",
        "target/coverage-run",
    ] {
        let output = target_hygiene("target_hygiene_reject_profile_dir", &[good], &[]);
        assert!(
            output.status.success(),
            "{good} wrongly rejected: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn target_hygiene_prunes_orphan_objects_and_nested_profile_dirs() {
    let root = std::env::temp_dir().join(format!("krusty-target-hygiene-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let deps = root.join("gate").join("deps");
    let nested = root.join("gate").join("debug").join("deps");
    let debug_deps = root.join("debug").join("deps");
    for dir in [&deps, &nested, &debug_deps] {
        fs::create_dir_all(dir).expect("create fake target tree");
    }
    let old_obj = deps.join("krusty-0123456789abcdef.abc.def.rcgu.o");
    let fresh_obj = deps.join("krusty-fedcba9876543210.abc.def.rcgu.o");
    let rlib = deps.join("libkrusty-0123456789abcdef.rlib");
    let old_debug_obj = debug_deps.join("survey-0123456789abcdef.abc.def.rcgu.o");
    let nested_obj = nested.join("krusty-0123456789abcdef.abc.def.rcgu.o");
    for file in [&old_obj, &fresh_obj, &rlib, &old_debug_obj, &nested_obj] {
        fs::write(file, b"x").expect("write fake artifact");
    }
    for old in [&old_obj, &rlib, &old_debug_obj] {
        let status = Command::new("touch")
            .args(["-t", "202001010000"])
            .arg(old)
            .status()
            .expect("age fake artifact");
        assert!(status.success());
    }

    let output = target_hygiene("target_hygiene_prune", &[root.to_str().unwrap(), "60"], &[]);
    assert!(
        output.status.success(),
        "prune failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(!old_obj.exists(), "old orphan object must be pruned");
    assert!(
        !old_debug_obj.exists(),
        "orphan objects are pruned under every profile dir"
    );
    assert!(
        fresh_obj.exists(),
        "objects younger than the cutoff may belong to a live rustc"
    );
    assert!(
        rlib.exists(),
        "only *.rcgu.o temporaries are pruned, never finished artifacts"
    );
    assert!(
        !root.join("gate").join("debug").exists(),
        "nested profile dir is junk by construction"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("gate/debug"),
        "removal must be reported: {stderr}"
    );
    assert!(
        stderr.contains("2 orphan"),
        "pruned object count must be reported: {stderr}"
    );
    fs::remove_dir_all(&root).ok();
}

#[cfg(unix)]
fn regression_fixture(name: &str, body: &str) -> (PathBuf, PathBuf) {
    let temp = std::env::temp_dir().join(format!(
        "krusty-conformance-regressions-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&temp);
    fs::create_dir_all(temp.join("bin")).expect("create regressions fixture directory");
    let binary = temp.join("conformance-bin");
    fs::write(&binary, body).expect("write regressions fixture");
    make_executable(&binary);
    let just_stub = temp.join("bin").join("just");
    fs::write(&just_stub, "#!/bin/sh\nexit 99\n").expect("write just stub");
    make_executable(&just_stub);
    (temp, binary)
}

#[cfg(unix)]
fn regression_threads() -> String {
    // Probe with the same pipeline scripts/conformance-regressions.sh uses: nproc is GNU
    // coreutils, getconf is POSIX and present on macOS, sysctl is the last resort.
    let probed = Command::new("sh")
        .args([
            "-c",
            "nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu",
        ])
        .output()
        .expect("probe the CPU count");
    assert!(
        probed.status.success(),
        "CPU count probe failed: {probed:?}"
    );
    let n = String::from_utf8(probed.stdout)
        .expect("CPU count is UTF-8")
        .trim()
        .parse::<u32>()
        .expect("CPU count is a number");
    n.min(4).to_string()
}

#[cfg(unix)]
#[test]
fn native_runner_rejects_a_missing_report_and_truncates_the_callers_copy() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture("native-missing-report", "#!/bin/sh\nexit 0\n");
    let report = temp.join("native-pct.txt");
    fs::write(&report, "100.0 9 9\n").expect("write stale Native report");

    let output = Command::new("bash")
        .arg(root.join("scripts").join("native-conformance-run.sh"))
        .arg(&binary)
        .arg(&report)
        .env("KRUSTY_NATIVE_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .output()
        .expect("run Native conformance fixture without a report");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read(&report).expect("read truncated report"), b"");
    assert_eq!(
        String::from_utf8(output.stderr).expect("native stderr is UTF-8"),
        "native-conformance-run: test did not write a valid \"<pct> <passed> <applicable>\" report\n"
    );
    fs::remove_dir_all(temp).expect("remove Native missing-report fixture");
}

#[cfg(unix)]
#[test]
fn native_runner_requires_a_fresh_byte_report_when_scoring_is_enabled() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "native-missing-byte-report",
        "#!/bin/sh\nprintf '100.0 1 1\\n' > \"$KRUSTY_NATIVE_CONFORMANCE_REPORT\"\n",
    );
    let report = temp.join("native-bytes.txt");
    fs::write(&report, "100.0 9 9\n").expect("write stale byte report");
    let output = Command::new("bash")
        .arg(root.join("scripts/native-conformance-run.sh"))
        .arg(binary)
        .env("KRUSTY_NATIVE_BYTE_REPORT", &report)
        .env("KRUSTY_TEST_THREADS", "1")
        .output()
        .expect("run Native byte-report fixture");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read(report).expect("read byte report"), b"");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "native-conformance-run: test did not write a valid KLIB byte report\n"
    );
    fs::remove_dir_all(temp).expect("remove fixture");
}

#[cfg(unix)]
#[test]
fn prebuilt_jvm_regressions_skip_the_runnable_target_modules() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "skip",
        "#!/usr/bin/env bash\nprintf 'bin=%s\\n' \"$KRUSTY_BIN\"\nprintf '%s\\n' \"$@\"\n",
    );
    let sibling = temp.join("krusty");
    fs::write(&sibling, "#!/bin/sh\nexit 0\n").expect("write sibling cli");
    make_executable(&sibling);

    let output = Command::new("bash")
        .arg(root.join("scripts").join("conformance-regressions.sh"))
        .arg(&binary)
        .arg("2.4.10")
        .env_remove("KRUSTY_BIN")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", temp.join("bin").display()),
        )
        .output()
        .expect("run conformance regressions");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("regressions stdout is UTF-8");
    assert_eq!(
        stdout,
        format!(
            "bin={}\n--skip\nkotlin_codegen_box_conformance\n--skip\nkotlin_box_native_conformance::\n--skip\nkotlin_box_wasm_conformance::\n--test-threads\n{}\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_cli_jvm_conformance::the_reference_compiler_reproduces_every_applicable_cli_case\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_bytecode_text_conformance::the_reference_compiler_reproduces_every_applicable_bytecode_text_case\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_bytecode_listing_conformance::the_reference_compiler_reproduces_every_applicable_bytecode_listing_case\n",
            sibling.display(),
            regression_threads(),
            sibling.display(),
            sibling.display(),
            sibling.display(),
        ),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[cfg(unix)]
#[test]
fn the_cli_reference_run_compiles_missing_recordings_unless_told_otherwise() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "cli-reference-recordings",
        "#!/usr/bin/env bash\nprintf '%s compile_missing=%s\\n' \"$1\" \
         \"${KRUSTY_CLASS_DUMP_COMPILE_MISSING:-unset}\"\n",
    );
    let run = |compile_missing: Option<&str>| {
        let mut command = Command::new("bash");
        command
            .arg(root.join("scripts").join("conformance-regressions.sh"))
            .arg(&binary)
            .arg("2.4.10")
            .env("KRUSTY_KOTLINC", "/bin/true")
            .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
            .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", temp.join("bin").display()),
            );
        match compile_missing {
            Some(value) => command.env("KRUSTY_CLASS_DUMP_COMPILE_MISSING", value),
            None => command.env_remove("KRUSTY_CLASS_DUMP_COMPILE_MISSING"),
        };
        let output = command.output().expect("run conformance regressions");
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("regressions stdout is UTF-8")
    };

    assert_eq!(
        run(None),
        "--skip compile_missing=unset\n--ignored compile_missing=1\n--ignored compile_missing=unset\n--ignored compile_missing=unset\n"
    );
    assert_eq!(
        run(Some("0")),
        "--skip compile_missing=0\n--ignored compile_missing=0\n--ignored compile_missing=0\n--ignored compile_missing=0\n"
    );
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_regressions_recipe_runs_the_script() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "recipe",
        "#!/usr/bin/env bash\nprintf 'bin=%s\\n' \"$KRUSTY_BIN\"\nprintf '%s\\n' \"$@\"\n",
    );
    let sibling = temp.join("krusty");
    fs::write(&sibling, "#!/bin/sh\nexit 0\n").expect("write sibling cli");
    make_executable(&sibling);

    let output = Command::new("just")
        .current_dir(&root)
        .arg("--justfile")
        .arg(root.join("justfile"))
        .arg("conformance-regressions")
        .arg(&binary)
        .arg("2.4.10")
        .env_remove("KRUSTY_BIN")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .output()
        .expect("run conformance-regressions recipe");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("recipe stdout is UTF-8");
    assert_eq!(
        stdout,
        format!(
            "bin={}\n--skip\nkotlin_codegen_box_conformance\n--skip\nkotlin_box_native_conformance::\n--skip\nkotlin_box_wasm_conformance::\n--test-threads\n{}\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_cli_jvm_conformance::the_reference_compiler_reproduces_every_applicable_cli_case\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_bytecode_text_conformance::the_reference_compiler_reproduces_every_applicable_bytecode_text_case\n\
             bin={}\n--ignored\n--exact\n\
             kotlin_bytecode_listing_conformance::the_reference_compiler_reproduces_every_applicable_bytecode_listing_case\n",
            sibling.display(),
            regression_threads(),
            sibling.display(),
            sibling.display(),
            sibling.display(),
        ),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[cfg(unix)]
#[test]
fn target_regressions_run_only_their_focused_module_after_provisioning() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "target-ownership",
        "#!/usr/bin/env bash\nprintf 'language=%s native=%s js=%s wasi=%s runner=%s\\n' \
         \"$KRUSTY_LANGUAGE_VERSION\" \"${KRUSTY_REQUIRE_NATIVE_CONFORMANCE:-0}\" \
         \"${KRUSTY_REQUIRE_WASM_JS_CONFORMANCE:-0}\" \
         \"${KRUSTY_REQUIRE_WASM_WASI_CONFORMANCE:-0}\" \
         \"${KRUSTY_MULTIMODULE_CONFORMANCE_RUNNER:-unset}\"\nprintf '%s\\n' \"$@\"\n",
    );
    let node = temp.join("bin").join("node");
    fs::write(&node, "#!/bin/sh\nexit 0\n").expect("write node stub");
    make_executable(&node);
    let path = format!("{}:/usr/bin:/bin", temp.join("bin").display());

    let native = Command::new("bash")
        .arg(root.join("scripts/target-conformance-regressions.sh"))
        .args(["native", binary.to_str().unwrap(), "2.4.10"])
        .env("KRUSTY_KOTLIN_NATIVE", &temp)
        .env_remove("KRUSTY_KOTLINC")
        .env_remove("KRUSTY_KOTLIN_BOX_DIR")
        .env("KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .env_remove("KRUSTY_REQUIRE_NATIVE_CONFORMANCE")
        .env_remove("KRUSTY_REQUIRE_WASM_JS_CONFORMANCE")
        .env_remove("KRUSTY_REQUIRE_WASM_WASI_CONFORMANCE")
        .env("PATH", &path)
        .output()
        .expect("run Native target regressions");
    assert_eq!(native.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(native.stdout).expect("Native stdout is UTF-8"),
        "language=2.4.10 native=1 js=0 wasi=0 runner=unset\n\
         kotlin_box_native_conformance::\n--skip\n\
         kotlin_box_native_conformance::kotlin_codegen_box_native_conformance\n\
         --test-threads\n1\n"
    );

    let wasm = Command::new("bash")
        .arg(root.join("scripts/target-conformance-regressions.sh"))
        .args(["wasm", binary.to_str().unwrap(), "2.4.10"])
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_DEPS_CACHE", &temp)
        .env_remove("KRUSTY_KOTLIN_BOX_DIR")
        .env("KRUSTY_TARGET_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .env_remove("KRUSTY_REQUIRE_NATIVE_CONFORMANCE")
        .env_remove("KRUSTY_REQUIRE_WASM_JS_CONFORMANCE")
        .env_remove("KRUSTY_REQUIRE_WASM_WASI_CONFORMANCE")
        .env("PATH", &path)
        .output()
        .expect("run Wasm target regressions");
    assert_eq!(wasm.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(wasm.stdout).expect("Wasm stdout is UTF-8"),
        format!(
            "language=2.4.10 native=0 js=1 wasi=1 runner=unset\n\
         kotlin_box_wasm_conformance::\n--skip\n\
         kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_js_conformance\n--skip\n\
         kotlin_box_wasm_conformance::kotlin_codegen_box_wasm_wasi_conformance\n\
         --test-threads\n{}\n",
            regression_threads()
        )
    );
    fs::remove_dir_all(temp).expect("remove target ownership fixture");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_regressions_keep_an_explicit_cli() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture(
        "cli",
        "#!/usr/bin/env bash\nprintf 'bin=%s\\n' \"$KRUSTY_BIN\"\n",
    );
    let output = Command::new("bash")
        .arg(root.join("scripts").join("conformance-regressions.sh"))
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_BIN", "/opt/krusty")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", temp.join("bin").display()),
        )
        .output()
        .expect("run conformance regressions");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        output.stdout,
        b"bin=/opt/krusty\nbin=/opt/krusty\nbin=/opt/krusty\nbin=/opt/krusty\n"
    );
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_regressions_fail_when_the_suite_fails() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture("fail", "#!/usr/bin/env bash\nexit 7\n");
    let output = Command::new("bash")
        .arg(root.join("scripts").join("conformance-regressions.sh"))
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "3")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", temp.join("bin").display()),
        )
        .output()
        .expect("run failing conformance regressions");
    assert_eq!(output.status.code(), Some(7));
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[cfg(unix)]
#[test]
fn prebuilt_conformance_regressions_enforce_the_deadline() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let (temp, binary) = regression_fixture("deadline", "#!/usr/bin/env bash\nsleep 10\n");
    let started = std::time::Instant::now();
    let output = Command::new("bash")
        .arg(root.join("scripts").join("conformance-regressions.sh"))
        .arg(&binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", &temp)
        .env("KRUSTY_CONFORMANCE_TIMEOUT_SECONDS", "1")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", temp.join("bin").display()),
        )
        .output()
        .expect("run delayed conformance regressions");
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(124));
    assert_eq!(
        String::from_utf8(output.stderr).expect("deadline stderr is UTF-8"),
        "conformance-regressions: timed out after 1s: Kotlin 2.4.10\n"
    );
    assert!(elapsed.as_secs() < 5, "deadline took {elapsed:?}");
    fs::remove_dir_all(temp).expect("remove regressions fixture");
}

#[test]
fn overlapping_callers_hold_distinct_servers_up_to_the_cap() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Condvar, Mutex};
    use std::thread;
    use std::time::Duration;

    let pool = super::ServerPool::<usize>::new();
    let next_id = AtomicUsize::new(0);
    let active = AtomicUsize::new(0);
    let max_active = AtomicUsize::new(0);
    let seen = Mutex::new(Vec::new());
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (entered_tx, entered_rx) = mpsc::channel();

    thread::scope(|scope| {
        for _ in 0..4 {
            let pool = &pool;
            let next_id = &next_id;
            let active = &active;
            let max_active = &max_active;
            let seen = &seen;
            let entered_tx = entered_tx.clone();
            let release = Arc::clone(&release);
            scope.spawn(move || {
                pool.with_server(
                    2,
                    || Some(next_id.fetch_add(1, Ordering::Relaxed)),
                    |id| {
                        let now = active.fetch_add(1, Ordering::AcqRel) + 1;
                        max_active.fetch_max(now, Ordering::Relaxed);
                        seen.lock().unwrap_or_else(|err| err.into_inner()).push(*id);
                        entered_tx.send(*id).expect("controller receives admission");

                        let (released, available) = &*release;
                        let released = released.lock().unwrap_or_else(|err| err.into_inner());
                        let (released, _) = available
                            .wait_timeout_while(released, Duration::from_secs(5), |released| {
                                !*released
                            })
                            .unwrap_or_else(|err| err.into_inner());
                        assert!(
                            *released,
                            "controller did not release an admitted server within 5 seconds"
                        );
                        active.fetch_sub(1, Ordering::AcqRel);
                    },
                )
                .expect("cap allows a server");
            });
        }
        drop(entered_tx);

        let first = entered_rx.recv_timeout(Duration::from_secs(5));
        let second = entered_rx.recv_timeout(Duration::from_secs(5));
        {
            let (released, available) = &*release;
            *released.lock().unwrap_or_else(|err| err.into_inner()) = true;
            available.notify_all();
        }

        let first = first.expect("first caller did not enter within 5 seconds");
        let second = second.expect("second caller did not enter concurrently within 5 seconds");
        assert_ne!(
            first, second,
            "concurrent callers must hold distinct server claims"
        );
    });

    let seen = seen.lock().unwrap_or_else(|err| err.into_inner());
    assert_eq!(seen.len(), 4, "every caller must complete");
    let mut ids = seen.clone();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        ids,
        vec![0, 1],
        "both servers must run, not a queue on the first"
    );
    assert_eq!(max_active.load(Ordering::Relaxed), 2);
    assert_eq!(next_id.load(Ordering::Relaxed), 2);
}

#[test]
fn a_finished_server_is_reused_instead_of_growing_the_pool() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let pool = super::ServerPool::new();
    let next_id = AtomicUsize::new(0);
    let mut seen = Vec::new();
    for _ in 0..4 {
        pool.with_server(
            2,
            || Some(next_id.fetch_add(1, Ordering::Relaxed)),
            |id| seen.push(*id),
        )
        .expect("server");
    }
    assert_eq!(seen, vec![0, 0, 0, 0]);
    assert_eq!(next_id.load(Ordering::Relaxed), 1);
}

/// A pool server that counts when it is stopped.
struct StoppedCounter(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Drop for StoppedCounter {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn budget(limit_mib: u64) -> std::sync::Arc<super::ServerBudget> {
    super::ServerBudget::new(
        Some(limit_mib),
        std::time::Duration::ZERO,
        std::time::Duration::from_secs(10),
    )
}

#[test]
fn a_pool_over_budget_stops_another_pools_idle_server_to_make_room() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let budget = budget(3000);
    let stopped = Arc::new(AtomicUsize::new(0));
    let first = super::ServerPool::resident(&budget, 2000);
    let second = super::ServerPool::resident(&budget, 2000);
    first
        .with_server(1, || Some(StoppedCounter(Arc::clone(&stopped))), |_| ())
        .expect("first pool's server");
    assert_eq!(stopped.load(Ordering::SeqCst), 0);

    second
        .with_server(1, || Some(StoppedCounter(Arc::clone(&stopped))), |_| ())
        .expect("second pool's server");

    assert_eq!(
        stopped.load(Ordering::SeqCst),
        1,
        "the second pool's server did not displace the first's idle one"
    );
}

#[test]
fn the_first_server_is_admitted_even_when_it_alone_exceeds_the_budget() {
    let budget = budget(1000);
    let pool = super::ServerPool::resident(&budget, 5000);
    let id = pool
        .with_server(1, || Some(7usize), |id| *id)
        .expect("a server over budget");
    assert_eq!(id, 7);
}

#[test]
fn a_busy_server_is_not_stopped_and_the_waiting_pool_takes_its_place_once_idle() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    let budget = budget(3000);
    let stopped = Arc::new(AtomicUsize::new(0));
    let first = super::ServerPool::resident(&budget, 2000);
    let second = super::ServerPool::resident(&budget, 2000);
    let first_was_stopped_when_second_started = AtomicBool::new(false);
    let (busy_tx, busy_rx) = mpsc::channel();

    std::thread::scope(|scope| {
        scope.spawn(|| {
            first
                .with_server(
                    1,
                    || Some(StoppedCounter(Arc::clone(&stopped))),
                    |_| {
                        busy_tx.send(()).expect("controller listens");
                        std::thread::sleep(Duration::from_millis(600));
                        assert_eq!(
                            stopped.load(Ordering::SeqCst),
                            0,
                            "a server was stopped while it was claimed"
                        );
                    },
                )
                .expect("first pool's server");
        });
        busy_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the first server became busy");
        second
            .with_server(
                1,
                || {
                    first_was_stopped_when_second_started
                        .store(stopped.load(Ordering::SeqCst) == 1, Ordering::SeqCst);
                    Some(StoppedCounter(Arc::clone(&stopped)))
                },
                |_| (),
            )
            .expect("second pool's server");
    });

    assert!(
        first_was_stopped_when_second_started.load(Ordering::SeqCst),
        "the second pool created its server before the first was released and stopped"
    );
}

#[test]
fn a_pool_that_cannot_grow_within_the_budget_waits_for_its_own_server() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    let budget = budget(1500);
    let pool = super::ServerPool::resident(&budget, 1000);
    let created = AtomicUsize::new(0);
    let (busy_tx, busy_rx) = mpsc::channel();

    std::thread::scope(|scope| {
        scope.spawn(|| {
            pool.with_server(
                2,
                || Some(created.fetch_add(1, Ordering::SeqCst)),
                |_| {
                    busy_tx.send(()).expect("controller listens");
                    std::thread::sleep(Duration::from_millis(300));
                },
            )
            .expect("first caller's server");
        });
        busy_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the first server became busy");
        pool.with_server(2, || Some(created.fetch_add(1, Ordering::SeqCst)), |_| ())
            .expect("the second caller's server");
    });

    assert_eq!(
        created.load(Ordering::SeqCst),
        1,
        "the pool grew past the budget instead of waiting for its busy server"
    );
}

#[test]
fn callers_that_race_a_full_budget_never_wait_on_an_idle_server() {
    use std::sync::mpsc;
    use std::time::Duration;

    let budget = budget(1500);
    let pool = super::ServerPool::resident(&budget, 1000);
    let (done_tx, done_rx) = mpsc::channel();

    std::thread::scope(|scope| {
        for _ in 0..16 {
            let done_tx = done_tx.clone();
            let pool = &pool;
            scope.spawn(move || {
                for _ in 0..500 {
                    pool.with_server(2, || Some(()), |_| std::thread::yield_now())
                        .expect("a server");
                }
                done_tx.send(()).expect("controller listens");
            });
        }
        for _ in 0..16 {
            done_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("a caller waited for a server that was already idle");
        }
    });
}

#[test]
fn the_default_budget_leaves_the_test_process_and_the_machine_their_memory() {
    use crate::common_core::server_pool::default_limit_mib;

    assert_eq!(default_limit_mib(7782), 4198, "a 7.6 GiB CI runner");
    assert_eq!(default_limit_mib(16100), 9660, "a 16 GiB workstation");
    assert_eq!(
        default_limit_mib(2000),
        0,
        "a host too small for any server"
    );
}

#[test]
fn a_pool_holds_one_server_per_cpu_between_one_and_six() {
    use crate::common_core::server_pool::pool_cap;

    assert_eq!(pool_cap(1), 1);
    assert_eq!(pool_cap(4), 4, "a 4-CPU runner is not left half idle");
    assert_eq!(pool_cap(64), 6);
}

#[test]
fn a_container_limit_below_the_host_memory_is_the_budgeted_memory() {
    use crate::common_core::server_pool::{cgroup_limit_bytes, effective_memory_mib};

    assert_eq!(effective_memory_mib(64_000, Some(4096 * 1024 * 1024)), 4096);
    assert_eq!(effective_memory_mib(7782, None), 7782, "no container limit");
    assert_eq!(
        effective_memory_mib(7782, Some(u64::MAX - 4095)),
        7782,
        "cgroup v1 reports no limit as a value near u64::MAX"
    );
    assert_eq!(cgroup_limit_bytes("max\n"), None);
    assert_eq!(cgroup_limit_bytes("4294967296\n"), Some(4_294_967_296));
}

#[test]
fn the_jvm_runner_and_asm_pools_keep_their_half_cpu_cap() {
    use crate::common_core::server_pool::server_pool_cap;

    if std::env::var_os("KRUSTY_SERVER_POOL").is_none() {
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        assert_eq!(server_pool_cap(), (cpus / 2).clamp(1, 6));
    }
}

#[test]
fn a_panicking_caller_releases_its_server_claim() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let pool = super::ServerPool::new();
    let next_id = AtomicUsize::new(0);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        pool.with_server(
            1,
            || Some(next_id.fetch_add(1, Ordering::Relaxed)),
            |_| panic!("test caller panic"),
        )
    }));
    assert!(panic.is_err());

    let reused = pool
        .with_server(
            1,
            || Some(next_id.fetch_add(1, Ordering::Relaxed)),
            |id| *id,
        )
        .expect("released server");
    assert_eq!(reused, 0);
    assert_eq!(next_id.load(Ordering::Relaxed), 1);
}

fn slow_test_script() -> PathBuf {
    PathBuf::from(krusty::toolchain::checkout_root())
        .join("scripts")
        .join("libtest-shards.sh")
}

fn run_slow_tests(log: &Path, threshold: &str) -> std::process::Output {
    Command::new("bash")
        .args([
            "-c",
            "source \"$1\"; libtest_slow_tests \"$2\" \"$3\"",
            "slow-tests",
        ])
        .arg(slow_test_script())
        .arg(log)
        .arg(threshold)
        .output()
        .expect("list slow tests")
}

#[test]
fn slow_tests_are_those_over_the_threshold() {
    let dir = std::env::temp_dir().join(format!("krusty-slow-tests-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("slow-test fixture dir");
    let log = dir.join("sample.log");
    fs::write(
        &log,
        "\
running 5 tests
test fast::one ... ok <0.001s>
test boundary::exact ... ok <0.200s>
test boundary::over ... ok <0.201s>
test slow::fails ... FAILED <1.500s>
test slow::skipped ... ignored
test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.70s
",
    )
    .expect("write sample log");

    let listed = run_slow_tests(&log, "200");
    assert!(
        listed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&listed.stderr)
    );
    assert_eq!(
        String::from_utf8(listed.stdout).expect("utf-8"),
        "1500\tslow::fails\n201\tboundary::over\n"
    );

    let shard = dir.join("shard-1-of-2.log");
    fs::write(&shard, "test other::case ... ok <0.250s>\n").expect("write shard log");
    let printed = Command::new("bash")
        .args([
            "-c",
            "source \"$1\"; KRUSTY_SLOW_TEST_MS=200 libtest_print_slow_tests \"$2\" \"$3\"",
            "print-slow-tests",
        ])
        .arg(slow_test_script())
        .arg(&log)
        .arg(&shard)
        .output()
        .expect("print slow tests");
    assert!(
        printed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&printed.stderr)
    );
    assert_eq!(
        String::from_utf8(printed.stdout).expect("utf-8"),
        "\
slow-test: summary count=3 threshold=200ms
slow-test: 1500ms bin=sample test=slow::fails
slow-test: 250ms bin=shard-1-of-2 test=other::case
slow-test: 201ms bin=sample test=boundary::over
"
    );

    let invalid = run_slow_tests(&log, "200ms");
    assert_eq!(invalid.status.code(), Some(2));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn phase_timing_records_start_duration_and_summary() {
    let helper = PathBuf::from(krusty::toolchain::checkout_root())
        .join("scripts")
        .join("phase-timing.sh");
    let temp = std::env::temp_dir().join(format!("krusty-phase-timing-{}", std::process::id()));
    fs::create_dir_all(&temp).expect("create phase timing directory");
    let log = temp.join("phases.tsv");
    let output = Command::new("bash")
        .args([
            "-c",
            "unset SECONDS; readonly SECONDS=0; source \"$1\"; phase_log_prefix=coverage; PHASE_TIMING_LOG=\"$2\"; phase_begin provision; phase_end provision; phase_begin build-cli; phase_end build-cli; phase_report",
            "phase-timing-test",
        ])
        .arg(&helper)
        .arg(&log)
        .output()
        .expect("run phase timing helper");
    assert!(
        output.status.success(),
        "phase timing failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "phase timing writes durations to stderr"
    );
    let stderr = String::from_utf8(output.stderr).expect("phase timing stderr is UTF-8");
    let lines = stderr.lines().collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "coverage: phase start provision",
            "coverage: phase provision 0s",
            "coverage: phase start build-cli",
            "coverage: phase build-cli 0s",
            "coverage: phases",
            "coverage: phase provision 0s",
            "coverage: phase build-cli 0s",
            "coverage: phase total 0s",
        ],
        "phase timing lines: {stderr}"
    );
    fs::remove_dir_all(temp).expect("remove phase timing directory");
}

#[cfg(unix)]
#[test]
fn phase_timing_coverage_run_prints_every_phase() {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    let temp = std::env::temp_dir().join(format!("krusty-coverage-phases-{}", std::process::id()));
    fs::create_dir_all(&temp).expect("create coverage phase directory");
    let bin_dir = temp.join("bin");
    fs::create_dir_all(&bin_dir).expect("create stub directory");
    let e2e_bin = temp.join("e2e");
    let unit_bin = temp.join("lsp-unit");
    let target = temp.join("target");
    let summary = temp.join("summary.json");
    let compiler_json = temp.join("compiler.json");
    let lsp_json = temp.join("lsp.json");
    let github_output = temp.join("github-output");
    fs::write(
        &e2e_bin,
        "#!/usr/bin/env bash\nif [ -n \"${GITHUB_OUTPUT:-}\" ]; then printf '%s\\n' 'compiler_e2e_binary=child-overwrite' >>\"$GITHUB_OUTPUT\"; fi\nprintf '%s\\n' 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'\n",
    )
    .expect("write e2e stub");
    fs::write(
        &unit_bin,
        "#!/usr/bin/env bash\nprintf '%s\\n' 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'\n",
    )
    .expect("write unit stub");
    fs::write(bin_dir.join("just"), "#!/bin/sh\nexit 0\n").expect("write just stub");
    fs::write(
        bin_dir.join("nproc"),
        "#!/bin/sh\n[ \"${STUB_CPU_SOURCE:-}\" = nproc ] || exit 1\nprintf '%s\\n' 7\n",
    )
    .expect("write nproc stub");
    fs::write(
        bin_dir.join("sysctl"),
        "#!/bin/sh\n[ \"${STUB_CPU_SOURCE:-}\" = sysctl ] || exit 1\n[ \"$*\" = '-n hw.ncpu' ] || exit 2\nprintf '%s\\n' 5\n",
    )
    .expect("write sysctl stub");
    let build_log = temp.join("builds.txt");
    fs::write(
        bin_dir.join("cargo"),
        "#!/usr/bin/env bash\nset -euo pipefail\nif [[ \"${1:-}\" == +* ]]; then shift; fi\ncmd=\"${1:-}\"; shift || true\ncase \"$cmd\" in\n  llvm-cov)\n    sub=\"${1:-}\"; shift || true\n    case \"$sub\" in\n      --version) exit 0 ;;\n      show-env) printf '%s\\n' true ;;\n      report)\n        out=\"\"\n        while [ $# -gt 0 ]; do\n          if [ \"$1\" = --output-path ]; then out=\"$2\"; shift 2; else shift; fi\n        done\n        mkdir -p \"$(dirname \"$out\")\"\n        printf '%s\\n' '{\"data\":[{\"totals\":{\"regions\":{\"covered\":1,\"count\":2},\"functions\":{\"covered\":1,\"count\":2},\"lines\":{\"covered\":1,\"count\":2},\"branches\":{\"covered\":1,\"count\":2}}}]}' >\"$out\"\n        ;;\n      *) echo \"unexpected llvm-cov $sub\" >&2; exit 2 ;;\n    esac\n    ;;\n  build)\n    printf '%s\\n' \"$*\" >>\"$STUB_BUILD_LOG\"\n    echo \"cargo-rustflags:${RUSTFLAGS-}\" >&2\n    echo \"cargo: visible stderr $*\" >&2\n    for need in \" -p krusty \" \" -p krusty-cli \" \" -p krusty-lsp \" \" --lib \" \" --bins \" \" --tests \"; do\n      case \" $* \" in\n        *\"$need\"*) ;;\n        *) echo \"unexpected build $*\" >&2; exit 2 ;;\n      esac\n    done\n    mkdir -p \"$CARGO_TARGET_DIR/coverage\"\n    printf '%s\\n' '#!/bin/sh' 'exit 0' >\"$CARGO_TARGET_DIR/coverage/krusty\"\n    printf '%s\\n' '#!/bin/sh' 'exit 0' >\"$CARGO_TARGET_DIR/coverage/krusty-lsp\"\n    chmod +x \"$CARGO_TARGET_DIR/coverage/krusty\" \"$CARGO_TARGET_DIR/coverage/krusty-lsp\"\n    if [[ \" $* \" == *\" --message-format=json \"* ]]; then\n      printf '%s\\n' \"{\\\"reason\\\":\\\"compiler-artifact\\\",\\\"package_id\\\":\\\"path+file:///workspace#krusty@0.0.1\\\",\\\"profile\\\":{\\\"test\\\":true},\\\"target\\\":{\\\"name\\\":\\\"e2e\\\",\\\"kind\\\":[\\\"test\\\"]},\\\"executable\\\":\\\"$E2E_BIN\\\"}\"\n      printf '%s\\n' \"{\\\"reason\\\":\\\"compiler-artifact\\\",\\\"package_id\\\":\\\"path+file:///workspace/crates/krusty-lsp#0.0.1\\\",\\\"profile\\\":{\\\"test\\\":true},\\\"target\\\":{\\\"name\\\":\\\"lsp-unit\\\",\\\"kind\\\":[\\\"lib\\\"]},\\\"executable\\\":\\\"$UNIT_BIN\\\"}\"\n    fi\n    ;;\n  test)\n    echo \"cargo: visible stderr $*\" >&2\n    if [[ \" $* \" == *\" --test e2e \"* ]]; then\n      printf '%s\\n' \"{\\\"profile\\\":{\\\"test\\\":true},\\\"executable\\\":\\\"$E2E_BIN\\\"}\"\n    else\n      printf '%s\\n' \"{\\\"profile\\\":{\\\"test\\\":true},\\\"executable\\\":\\\"$UNIT_BIN\\\"}\"\n    fi\n    ;;\n  *) echo \"unexpected cargo $cmd $*\" >&2; exit 2 ;;\nesac\n",
    )
    .expect("write cargo stub");
    for name in ["e2e", "lsp-unit", "just", "cargo", "nproc", "sysctl"] {
        let path = if matches!(name, "just" | "cargo" | "nproc" | "sysctl") {
            bin_dir.join(name)
        } else if name == "e2e" {
            e2e_bin.clone()
        } else {
            unit_bin.clone()
        };
        make_executable(&path);
    }

    let run_coverage = |cpu_source: &str| {
        fs::write(&github_output, "").expect("reset owned workflow output");
        Command::new("bash")
            .arg(root.join("scripts").join("coverage.sh"))
            .arg(&summary)
            .env("HOME", &temp)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    bin_dir.display(),
                    std::env::var("PATH").expect("test process PATH")
                ),
            )
            .env("CARGO_TARGET_DIR", &target)
            .env("KRUSTY_COVERAGE_TARGET_DIR", &target)
            .env("KRUSTY_COVERAGE_COMPILER_JSON", &compiler_json)
            .env("KRUSTY_COVERAGE_LSP_JSON", &lsp_json)
            .env("KRUSTY_TEST_JOBS", "1")
            .env("KRUSTY_TEST_THREADS", "1")
            .env("GITHUB_OUTPUT", &github_output)
            .env("RUSTFLAGS", "-Z threads=4")
            .env("E2E_BIN", &e2e_bin)
            .env("UNIT_BIN", &unit_bin)
            .env("STUB_BUILD_LOG", &build_log)
            .env("STUB_CPU_SOURCE", cpu_source)
            .output()
            .expect("run coverage with stubbed toolchain")
    };
    let output = run_coverage("nproc");
    let stderr = String::from_utf8(output.stderr).expect("coverage stderr is UTF-8");
    assert!(
        output.status.success(),
        "coverage stub run failed: {stderr}"
    );
    assert_eq!(
        fs::read_to_string(&github_output).expect("read workflow output"),
        "",
        "a test binary never writes the coverage run's workflow output"
    );
    assert!(e2e_bin.is_file(), "published executable remains available");
    assert!(
        stderr.contains("cargo: visible stderr"),
        "compiler test build hid cargo stderr: {stderr}"
    );
    let builds = fs::read_to_string(&build_log).unwrap_or_default();
    assert_eq!(
        builds.lines().count(),
        1,
        "coverage must compile and discover its executables in one cargo invocation: {builds}"
    );
    assert_eq!(
        stderr
            .lines()
            .filter_map(|line| line.strip_prefix("cargo-rustflags:"))
            .collect::<Vec<_>>(),
        ["-Z threads=4 -Z threads=7"],
        "nproc frontend threads were not appended: {stderr}"
    );
    fs::write(&build_log, "").expect("reset build log");
    let fallback_output = run_coverage("sysctl");
    let fallback_stderr =
        String::from_utf8(fallback_output.stderr).expect("fallback coverage stderr is UTF-8");
    assert!(
        fallback_output.status.success(),
        "coverage sysctl fallback run failed: {fallback_stderr}"
    );
    assert_eq!(
        fs::read_to_string(&github_output).expect("read fallback workflow output"),
        ""
    );
    assert_eq!(
        fallback_stderr
            .lines()
            .filter_map(|line| line.strip_prefix("cargo-rustflags:"))
            .collect::<Vec<_>>(),
        ["-Z threads=4 -Z threads=5"],
        "sysctl frontend threads were not appended: {fallback_stderr}"
    );
    let starts = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("coverage: phase start "))
        .collect::<Vec<_>>();
    assert_eq!(
        starts,
        [
            "provision",
            "instrument",
            "build-compiler",
            "test-lsp-unit",
            "test-e2e",
            "report-compiler",
            "report-lsp",
        ],
        "phase starts: {stderr}"
    );
    for name in starts {
        assert!(
            stderr.contains(&format!("coverage: phase {name} "))
                && stderr
                    .lines()
                    .any(|line| line.starts_with(&format!("coverage: phase {name} "))
                        && line.rsplit_once(' ').is_some_and(|(_, seconds)| {
                            seconds.ends_with('s')
                                && seconds[..seconds.len() - 1]
                                    .chars()
                                    .all(|ch| ch.is_ascii_digit())
                        })),
            "missing duration for {name}: {stderr}"
        );
    }
    assert!(
        stderr
            .lines()
            .any(|line| line.starts_with("coverage: phase total ")
                && line
                    .rsplit_once(' ')
                    .is_some_and(|(_, seconds)| seconds.ends_with('s'))),
        "missing phase total: {stderr}"
    );
    assert!(summary.is_file(), "coverage summary was not written");

    fs::write(
        &unit_bin,
        "#!/usr/bin/env bash\nprintf '%s\\n' 'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'\nexit 7\n",
    )
    .expect("write failing unit stub");
    let failed_unit = run_coverage("nproc");
    assert_eq!(failed_unit.status.code(), Some(1));
    assert!(
        fs::read_to_string(&github_output).unwrap().is_empty(),
        "failed coverage must not publish an executable"
    );
    let failed_unit_stderr =
        String::from_utf8(failed_unit.stderr).expect("coverage stderr is UTF-8");
    assert!(
        failed_unit_stderr.contains("coverage: lsp-unit exited with status 7"),
        "coverage hid unit failure: {failed_unit_stderr}"
    );

    fs::write(
        &unit_bin,
        "#!/usr/bin/env bash\nprintf '%s\\n' 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'\n",
    )
    .expect("restore unit stub");
    fs::write(
        &e2e_bin,
        "#!/usr/bin/env bash\nprintf '%s\\n' 'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s'\nexit 9\n",
    )
    .expect("write failing e2e stub");
    let failed_e2e = run_coverage("nproc");
    assert_eq!(failed_e2e.status.code(), Some(1));
    assert!(
        fs::read_to_string(&github_output).unwrap().is_empty(),
        "failed e2e coverage must not publish an executable"
    );
    let failed_e2e_stderr = String::from_utf8(failed_e2e.stderr).expect("coverage stderr is UTF-8");
    assert!(
        failed_e2e_stderr.contains("coverage: e2e exited with status 9"),
        "coverage hid e2e failure: {failed_e2e_stderr}"
    );
    fs::remove_dir_all(temp).expect("remove coverage phase directory");
}

const DIAGNOSTICS_TEST: &str =
    "kotlin_diagnostics_jvm_conformance::krusty_rejects_what_kotlinc_rejects_in_its_diagnostics_test_data";
const DIAGNOSTICS_LEDGER_TEST: &str =
    "kotlin_diagnostics_ledger_jvm_conformance::krusty_reports_kotlinc_s_diagnostics_in_its_diagnostics_test_data";

/// The `--list` reply of a binary that has every test it is asked for: the `--exact` filter, the
/// sixth argument of `--list --format terse --ignored --exact <test>`.
const LISTS_EVERY_TEST: &str = "\"$6: test\"";

/// A conformance binary stand-in that prints the shell word `listed` for `--list` and otherwise
/// runs `run`.
#[cfg(unix)]
fn diagnostics_fixture(name: &str, listed: &str, run: &str) -> (PathBuf, PathBuf) {
    regression_fixture(
        &format!("diagnostics-{name}"),
        &format!(
            "#!/usr/bin/env bash\nif [ \"$1\" = --list ]; then\n  printf '%s' {listed}\n  exit 0\nfi\n{run}\n"
        ),
    )
}

#[cfg(unix)]
fn run_diagnostics_conformance(temp: &Path, binary: &Path, timeout: &str) -> std::process::Output {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    Command::new("bash")
        .arg(root.join("scripts").join("diagnostics-conformance.sh"))
        .arg(binary)
        .arg("2.4.10")
        .env("KRUSTY_KOTLINC", "/bin/true")
        .env("KRUSTY_KOTLIN_BOX_DIR", temp)
        .env("KRUSTY_DIAGNOSTICS_TIMEOUT_SECONDS", timeout)
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", temp.join("bin").display()),
        )
        .output()
        .expect("run diagnostics conformance")
}

#[cfg(unix)]
#[test]
fn diagnostics_conformance_refuses_a_binary_without_its_test() {
    let (temp, binary) = diagnostics_fixture("stale", "''", "exit 0");
    let output = run_diagnostics_conformance(&temp, &binary, "30");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).expect("stderr is UTF-8"),
        format!(
            "diagnostics-conformance: {} has no ignored test {DIAGNOSTICS_TEST}\n",
            binary.display()
        )
    );
    fs::remove_dir_all(temp).expect("remove diagnostics fixture");
}

#[cfg(unix)]
#[test]
fn diagnostics_conformance_runs_every_lane_and_keeps_the_first_failure() {
    let (temp, binary) = diagnostics_fixture(
        "status",
        LISTS_EVERY_TEST,
        "printf '%s\\n' \"$*\"\n[ \"$3\" = kotlin_diagnostics_jvm_conformance::krusty_rejects_what_kotlinc_rejects_in_its_diagnostics_test_data ] && exit 7\nexit 3",
    );
    let output = run_diagnostics_conformance(&temp, &binary, "30");
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        format!(
            "--ignored --exact {DIAGNOSTICS_TEST} --nocapture\n\
             --ignored --exact {DIAGNOSTICS_LEDGER_TEST} --nocapture\n"
        )
    );
    fs::remove_dir_all(temp).expect("remove diagnostics fixture");
}

#[cfg(unix)]
#[test]
fn diagnostics_conformance_enforces_its_deadline() {
    let (temp, binary) = diagnostics_fixture("deadline", LISTS_EVERY_TEST, "sleep 10");
    let started = std::time::Instant::now();
    let output = run_diagnostics_conformance(&temp, &binary, "1");
    assert_eq!(output.status.code(), Some(124));
    assert_eq!(
        String::from_utf8(output.stderr).expect("stderr is UTF-8"),
        format!(
            "diagnostics-conformance: timed out after 1s: {DIAGNOSTICS_TEST}, Kotlin 2.4.10\n\
             diagnostics-conformance: timed out after 1s: {DIAGNOSTICS_LEDGER_TEST}, Kotlin 2.4.10\n"
        )
    );
    assert!(started.elapsed().as_secs() < 8);
    fs::remove_dir_all(temp).expect("remove diagnostics fixture");
}
