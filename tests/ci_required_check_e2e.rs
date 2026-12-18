//! The `ci-and-conformance` job in `.github/workflows/ci.yml`: the single non-matrix check a branch
//! ruleset can require in place of individual jobs, green only when every merge gate is green.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const AGGREGATE: &str = "ci-and-conformance";

fn workflow() -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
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

/// The aggregate's result variables, in the order its log names them.
const RESULT_VARIABLES: [&str; 11] = [
    "CI_RESULT",
    "LINT_RESULT",
    "PLUGIN_HOST_RESULT",
    "E2E_RESULT",
    "CONFORMANCE_RESULT",
    "GRADLE_PLUGIN_RESULT",
    "GRADLE_RESULT",
    "MAVEN_RESULT",
    "BUILD_TOOLS_RESULT",
    "ANALYSIS_API_RESULT",
    "BAZEL_RESULT",
];

fn run_predicate(script: &str, results: [&str; 11]) -> std::process::Output {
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
    let run = |results: [&str; 11]| run_predicate(&script, results);
    let success = ["success"; 11];
    let output = run(success);
    assert!(
        output.status.success(),
        "all-success aggregate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ci: success\nlint: success\nplugin-host: success\ne2e: success\nconformance: success\nbuild-gradle-plugin: success\ngradle: success\nmaven: success\nbuild-tools: success\nanalysis-api: success\nbazel: success\n",
        "the log names every dependency result"
    );

    let gates = [
        "ci",
        "lint",
        "plugin-host",
        "e2e",
        "conformance",
        "build-gradle-plugin",
        "gradle",
        "maven",
        "build-tools",
        "analysis-api",
        "bazel",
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
                "lint, plugin host tests, the own test suites (including KLIB implementation coverage), e2e, conformance (including KLIB semantics), every Gradle gate, the Maven goal, every build-tools lane, the Analysis API session provider, and every Bazel lane must succeed\n",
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
