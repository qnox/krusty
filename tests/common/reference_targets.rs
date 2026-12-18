//! The reference compilers as oracles: kotlinc, kotlinc-js, kotlinc-wasm and kotlinc-native.
//!
//! A test asks one what it does with a source set on its target: whether it accepts it, and every
//! error it reports, located and complete. kotlinc-native also answers what a program's `box()`
//! returns. The answer is recorded in the shared reference archive under the exact compiler
//! version (see `byte_dump`), so a later run replays it and the reference compiler runs only for a
//! source set it has not seen.
//!
//! kotlinc-js and kotlinc-wasm ship in the kotlinc distribution every test run provisions.
//! kotlinc-native is its own distribution (`just kotlin-native`), named by `KRUSTY_KOTLIN_NATIVE`.
//! Without it a recorded answer still replays; an unrecorded one is unavailable. The
//! normal CI integration suite and focused local `just klib-semantics` recipe turn that into a
//! failure with `KRUSTY_REQUIRE_KOTLIN_NATIVE`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use krusty::compilation_target::CompilationTarget;

use super::reference_recording_support::{recorded, run_program_bounded};

/// What a compiler did with a source set: whether it accepted it, and every error it reported in
/// emission order. Each error is one complete block, `file:line:column: message`, with any further
/// message lines after a newline as `| line`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilerOutcome {
    pub accepted: bool,
    pub errors: Vec<String>,
}

impl CompilerOutcome {
    /// A reference compiler's outcome from its exit status and stderr. A rejection must name its
    /// errors and an acceptance must have none: anything else is a failed or misconfigured
    /// invocation, which is never an answer to record.
    fn from_run(status: i32, stderr: &str) -> Self {
        let mut errors: Vec<String> = Vec::new();
        for line in super::common::reference_error_blocks_from(stderr) {
            match errors.last_mut() {
                Some(block) if line.starts_with("| ") => {
                    block.push('\n');
                    block.push_str(&line);
                }
                _ => errors.push(line),
            }
        }
        let accepted = status == 0;
        assert!(
            accepted == errors.is_empty(),
            "the reference compiler exited with {status} and reported {} error(s):\n{stderr}",
            errors.len()
        );
        Self { accepted, errors }
    }

    /// Length-delimited: an error block may span lines, and is recorded as one entry.
    fn encode(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::from([("accepted".to_string(), vec![u8::from(self.accepted)])]);
        for (index, error) in self.errors.iter().enumerate() {
            files.insert(format!("error-{index:04}"), error.clone().into_bytes());
        }
        files
    }

    fn decode(files: &BTreeMap<String, Vec<u8>>) -> Self {
        let accepted = match files.get("accepted").map(Vec::as_slice) {
            Some([0]) => false,
            Some([1]) => true,
            other => panic!("a reference recording with no acceptance: {other:?}"),
        };
        let errors = files
            .iter()
            .filter(|(name, _)| name.starts_with("error-"))
            .map(|(_, bytes)| String::from_utf8(bytes.clone()).expect("recorded text is UTF-8"))
            .collect();
        Self { accepted, errors }
    }
}

/// These callers supply original source text, before source writing or FILE splitting. Include
/// target options in the recording key as well as the invocation so a default-mode answer cannot
/// be replayed for an explicitly checked compilation.
fn reference_compilation_arguments(
    target: CompilationTarget,
    sources: &[(&str, &str)],
    arguments: &[String],
) -> Vec<String> {
    let mut arguments = arguments.to_vec();
    if matches!(
        target,
        CompilationTarget::WasmJs | CompilationTarget::WasmWasi
    ) {
        let original = sources
            .iter()
            .map(|(_, source)| *source)
            .collect::<Vec<_>>()
            .join("\n");
        let options = krusty::conformance::WasmCompilerOptions::from_source(&original)
            .expect("valid original Wasm compilation options");
        arguments.extend(
            options
                .reference_arguments(target)
                .iter()
                .map(|argument| (*argument).to_owned()),
        );
    }
    arguments
}

/// What the reference compiler for `target` does with `sources`. `None` when kotlinc-native is not
/// provisioned and no recording exists; the kotlinc distribution is always provisioned.
pub fn reference_outcome(
    target: CompilationTarget,
    sources: &[(&str, &str)],
    args: &[String],
) -> Option<CompilerOutcome> {
    let invocation_arguments = reference_compilation_arguments(target, sources, args);
    let args = invocation_arguments.as_slice();
    let files = recorded(target, "outcome", sources, args, |work| {
        let outcome = if target == CompilationTarget::Jvm {
            let (status, stderr) = super::common::reference_compiler_run(sources, args);
            CompilerOutcome::from_run(status, &stderr)
        } else {
            let paths = super::common::write_fixture_sources(work, sources);
            let run = run_reference(target, work, &paths, args, Output::Library)?;
            CompilerOutcome::from_run(run.status, &run.stderr)
        };
        Some(outcome.encode())
    })?;
    Some(CompilerOutcome::decode(&files))
}

/// The `kotlinc-native` arguments and libraries a program's directives select (the atomicfu plugin
/// and runtime for `// WITH_ATOMICFU`), as kotlinc's own box runner passes them.
pub fn kotlin_native_directive_arguments(source: &str) -> Vec<String> {
    let mut arguments = krusty::conformance::platform_compiler_configuration(
        source,
        krusty::conformance::TestTarget::Native,
    )
    .unwrap_or_else(|reason| panic!("{reason}"))
    .arguments;
    for library in krusty::toolchain::klib_libraries_for(source, CompilationTarget::Native)
        .unwrap_or_else(|reason| panic!("{reason}"))
    {
        arguments.extend(["-l".to_string(), library.display().to_string()]);
    }
    arguments
}

/// What `box()` answers when kotlinc-native builds and runs `source`. `None` when kotlin-native is
/// not provisioned and no recording exists. The program must not crash; see
/// [`kotlin_native_box_run`] for one that may.
pub fn kotlin_native_box(source: &str) -> Option<String> {
    kotlin_native_box_run(source).map(|run| match run {
        NativeBoxRun::Answer(answer) => answer,
        NativeBoxRun::Signal(signal) => {
            panic!("the kotlinc-native program died of signal {signal}")
        }
        NativeBoxRun::Rejected => panic!("kotlinc-native rejected a box program"),
    })
}

/// How a kotlinc-native `box()` program ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeBoxRun {
    /// It exited normally after printing `box()`'s answer.
    Answer(String),
    /// A signal killed it, such as the segmentation fault of a load through address zero.
    Signal(i32),
    /// kotlinc-native failed building it, as a compiler crash does.
    Rejected,
}

/// How the program kotlinc-native builds from `source` ends: `box()`'s answer, or the signal that
/// killed it. `None` when kotlin-native is not provisioned and no recording exists.
pub fn kotlin_native_box_run(source: &str) -> Option<NativeBoxRun> {
    kotlin_native_box_run_with(source, &[])
}

/// Run the Native box with explicit compiler arguments and preserve its exit signal.
pub fn kotlin_native_box_run_with(source: &str, args: &[String]) -> Option<NativeBoxRun> {
    let program = format!("{source}\nfun main() {{ print(box()) }}\n");
    let sources = [("box.kt", program.as_str())];
    let files = recorded(
        CompilationTarget::Native,
        "program",
        &sources,
        args,
        |work| {
            // The directives are part of the recorded source, so the recording key leaves out the
            // host-specific paths of the arguments they select, and a replay needs none of them.
            let mut arguments = kotlin_native_directive_arguments(source);
            arguments.extend(args.iter().cloned());
            let paths = super::common::write_fixture_sources(work, &sources);
            let built = run_reference(
                CompilationTarget::Native,
                work,
                &paths,
                &arguments,
                Output::Program,
            )?;
            if built.status != 0 {
                return Some(BTreeMap::from([(
                    "rejected".to_string(),
                    built.stderr.clone().into_bytes(),
                )]));
            }
            let run = run_program_bounded(std::process::Command::new(work.join("program.kexe")));
            if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&run.status) {
                return Some(BTreeMap::from([(
                    "signal".to_string(),
                    signal.to_string().into_bytes(),
                )]));
            }
            assert!(
                run.status.success(),
                "the kotlinc-native program exited with {}:\n{}",
                run.status,
                String::from_utf8_lossy(&run.stderr)
            );
            Some(BTreeMap::from([("stdout".to_string(), run.stdout)]))
        },
    )?;
    let text = |name: &str| {
        files
            .get(name)
            .map(|bytes| String::from_utf8(bytes.clone()).expect("recorded text is UTF-8"))
    };
    if files.contains_key("rejected") {
        return Some(NativeBoxRun::Rejected);
    }
    Some(match (text("stdout"), text("signal")) {
        (Some(stdout), None) => NativeBoxRun::Answer(stdout),
        (None, Some(signal)) => {
            NativeBoxRun::Signal(signal.parse().expect("a recorded signal number"))
        }
        other => panic!("a box recording holds either stdout or a signal: {other:?}"),
    })
}

enum Output {
    /// Analyze and serialize a KLIB: every frontend diagnostic, no native code generation.
    Library,
    /// Build an executable `program.kexe` in the work directory.
    Program,
}

#[path = "reference_targets/invocation.rs"]
mod invocation;
use invocation::Reference;

/// Run the same compiler for recorded rejection outcomes and freshly imported producer artifacts.
fn run_reference(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    output: Output,
) -> Option<Reference> {
    // The caller records the outcome itself, so the library is not recorded a second time.
    invocation::run_live(target, work, paths, args, matches!(output, Output::Program))
        .map(|(run, _)| run)
}

#[cfg(test)]
mod tests {
    use super::{reference_compilation_arguments, CompilerOutcome};
    use krusty::compilation_target::CompilationTarget;

    #[test]
    fn original_case_options_enter_the_recorded_and_invoked_arguments() {
        let source = include_str!("../box_regressions/arrayStoreIndexAfterValue.kt");
        let existing = vec!["-progressive".to_owned()];
        for target in [CompilationTarget::WasmJs, CompilationTarget::WasmWasi] {
            assert_eq!(
                reference_compilation_arguments(target, &[("Case.kt", source)], &existing),
                ["-progressive", "-Xwasm-enable-array-range-checks"]
            );
        }
        for target in [
            CompilationTarget::Jvm,
            CompilationTarget::Native,
            CompilationTarget::Js,
        ] {
            assert_eq!(
                reference_compilation_arguments(target, &[("Case.kt", source)], &existing),
                existing
            );
        }
    }

    #[test]
    #[should_panic(expected = "exited with 1 and reported 0 error(s)")]
    fn a_failed_invocation_without_errors_is_not_an_answer() {
        CompilerOutcome::from_run(1, "error: could not find the standard library\n");
    }

    #[test]
    #[should_panic(expected = "exited with 0 and reported 1 error(s)")]
    fn an_acceptance_with_errors_is_not_an_answer() {
        CompilerOutcome::from_run(0, "/w/V.kt:1:1: error: something\n");
    }

    #[test]
    fn a_multiline_error_round_trips_as_one_entry() {
        let outcome = CompilerOutcome::from_run(
            1,
            "/w/V.kt:1:1: error: first line\nsecond line\n/w/V.kt:2:3: error: next\n",
        );
        assert_eq!(
            outcome,
            CompilerOutcome {
                accepted: false,
                errors: vec![
                    "V.kt:1:1: first line\n| second line".to_string(),
                    "V.kt:2:3: next".to_string(),
                ],
            }
        );
        assert_eq!(CompilerOutcome::decode(&outcome.encode()), outcome);
    }
}
