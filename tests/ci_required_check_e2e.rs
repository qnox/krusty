//! The jobs of `.github/workflows/ci.yml`: the `ci-and-conformance` job, the single non-matrix check
//! a branch ruleset can require in place of individual jobs, green only when every merge gate is
//! green, and the build settings other jobs depend on.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const AGGREGATE: &str = "ci-and-conformance";

fn workflow() -> String {
    let root = PathBuf::from(krusty::toolchain::checkout_root());
    fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci workflow")
}

/// The text of one top-level job, from its `  <id>:` line up to the next job.
fn job<'a>(workflow: &'a str, id: &str) -> &'a str {
    let header = format!("\n  {id}:\n");
    let start = workflow
        .find(&header)
        .unwrap_or_else(|| panic!("ci.yml has a `{id}` job"))
        + 1;
    let rest = &workflow[start..];
    let mut offset = 0;
    for (index, line) in rest.split_inclusive('\n').enumerate() {
        let next_job = line
            .strip_prefix("  ")
            .is_some_and(|key| !key.starts_with([' ', '#', '\n']));
        if index > 0 && next_job {
            return &rest[..offset];
        }
        offset += line.len();
    }
    rest
}

/// The body of the job's only `run: |` step, de-indented.
fn run_script(job: &str) -> String {
    let marker = "run: |\n";
    let start = job.find(marker).expect("the aggregate has a run step") + marker.len();
    let mut script = String::new();
    for line in job[start..].lines() {
        if line.trim().is_empty() {
            script.push('\n');
            continue;
        }
        let Some(stripped) = line.strip_prefix("          ") else {
            break;
        };
        script.push_str(stripped);
        script.push('\n');
    }
    script
}

/// The aggregate's result variables, in the order its log names them: job results, then the
/// outcomes of the checks folded into `plugin-host` and `tool-checks`.
const RESULT_VARIABLES: [&str; 15] = [
    "CI_RESULT",
    "LINT_RESULT",
    "PLUGIN_HOST_RESULT",
    "PLUGIN_HOST_TESTS",
    "GRADLE_PLUGIN_BUILD",
    "MAVEN_PLUGIN_BUILD",
    "ANALYSIS_API",
    "E2E_RESULT",
    "CONFORMANCE_RESULT",
    "GRADLE_RESULT",
    "TOOL_CHECKS_RESULT",
    "BUILD_TOOLS",
    "MAVEN_VERIFY",
    "BAZEL_8_4_2",
    "BAZEL_9_3_1",
];

fn run_predicate(script: &str, results: [&str; 15]) -> std::process::Output {
    let mut child = Command::new("bash")
        .arg("-s")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .envs(RESULT_VARIABLES.into_iter().zip(results))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn bash");
    child
        .stdin
        .take()
        .expect("bash stdin")
        .write_all(script.as_bytes())
        .expect("write aggregate script");
    child.wait_with_output().expect("wait for bash")
}

#[test]
fn aggregate_passes_only_when_every_merge_gate_succeeded() {
    let workflow = workflow();
    let script = run_script(job(&workflow, AGGREGATE));
    let run = |results: [&str; 15]| run_predicate(&script, results);
    let success = ["success"; 15];
    let output = run(success);
    assert!(
        output.status.success(),
        "all-success aggregate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ci: success\nlint: success\nplugin-host: success\n  plugin host tests: success\n  Gradle plugin build: success\n  Maven plugin build: success\n  Analysis API session provider: success\ne2e: success\nconformance: success\ngradle: success\ntool-checks: success\n  build-tools: success\n  Maven verify goal: success\n  Bazel 8.4.2: success\n  Bazel 9.3.1: success\n",
        "the log names every dependency result"
    );

    let gates = [
        "ci",
        "lint",
        "plugin-host",
        "plugin host tests",
        "Gradle plugin build",
        "Maven plugin build",
        "Analysis API session provider",
        "e2e",
        "conformance",
        "gradle",
        "tool-checks",
        "build-tools",
        "Maven verify goal",
        "Bazel 8.4.2",
        "Bazel 9.3.1",
    ];
    for (gate, index) in gates.into_iter().zip(0..) {
        for result in ["failure", "cancelled", "skipped", ""] {
            let mut results = success;
            results[index] = result;
            let output = run(results);
            assert!(
                !output.status.success(),
                "{gate}={result:?} incorrectly passed"
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stderr),
                "lint, plugin host tests, the Gradle and Maven plugin builds, the Analysis API session provider, the own test suites (including KLIB implementation coverage), e2e, conformance (including KLIB semantics), every Gradle gate, every build-tools lane, the Maven goal, and every Bazel lane must succeed\n",
                "{gate}={result:?}"
            );
        }
    }
}

/// The older JDKs serve only the JVM row's corpora, so every other target row installs JDK 25 alone.
#[test]
fn only_the_jvm_conformance_row_installs_the_older_jdks() {
    let workflow = workflow();
    let conformance = job(&workflow, "conformance");
    let setups: Vec<&str> = conformance
        .split("\n      - ")
        .filter(|step| step.contains("actions/setup-java@"))
        .collect();
    assert_eq!(setups.len(), 2, "one JDK step per row kind: {setups:#?}");
    let jvm = setups
        .iter()
        .find(|step| step.contains("if: matrix.target == 'jvm'"))
        .expect("a JVM-only JDK step");
    for release in ["8.0.", "11.0.", "17.0.", "21.0.", "25.0."] {
        assert!(jvm.contains(release), "the JVM row installs {release}");
    }
    let other = setups
        .iter()
        .find(|step| step.contains("if: matrix.target != 'jvm'"))
        .expect("a step for the other targets");
    assert!(other.contains("25.0.5"), "the other rows install JDK 25");
    for release in ["8.0.", "11.0.", "17.0.", "21.0."] {
        assert!(!other.contains(release), "the other rows skip {release}");
    }
}

#[test]
fn the_binaries_the_lanes_sample_keep_frame_pointers() {
    let workflow = workflow();
    let build = job(&workflow, "build-tool-bins");
    assert_eq!(
        build
            .matches("\n    env:\n      RUSTFLAGS: -C force-frame-pointers=yes\n")
            .count(),
        1,
        "scripts/ci-perf.sh unwinds by frame pointer"
    );
}
