//! The exact Kotlin/Wasm reference compiler's program, run under Node.js, for an owning test that
//! compares a product program with what the reference target observes.

use krusty::compilation_target::CompilationTarget;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::reference_invocation_support::{library_identities, run_reference};
use crate::reference_recording_support::recorded;

const STDOUT: &str = "@stdout";
const FAILURE: &str = "@failure";

/// Compile `paths` with the exact Kotlin/Wasm reference compiler for `target` into an executable
/// and run its `main` under Node.js, returning its standard output. The program is linked from
/// the KLIB the reference compiler first produces, as a Kotlin/Wasm build does. `None` when the
/// reference compiler is not provisioned; `Err` with the step's output when a step fails.
pub fn run_wasm_reference_program(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
) -> Option<Result<String, String>> {
    run_wasm_reference_program_with(target, work, paths, &[])
}

/// Run the Kotlin/Wasm reference with explicit KLIB compilation arguments, for example language
/// settings and the common sources of a multiplatform module.
pub fn run_wasm_reference_program_with(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
) -> Option<Result<String, String>> {
    run_wasm_reference_program_against(target, work, paths, args, &[])
}

/// [`run_wasm_reference_program_with`] for a program that also reads the unpacked KLIB
/// directories `libraries`, such as one krusty wrote: the reference compiler compiles `paths`
/// against them and the program links them. The recording keys on a digest of every file each
/// library holds, never on where it sits.
pub fn run_wasm_reference_program_against(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    libraries: &[&Path],
) -> Option<Result<String, String>> {
    // The program and its run are recorded under the exact compiler identity like the KLIB they
    // link: a later run with the same sources and arguments replays the answer instead of starting
    // the reference compiler's JVM and Node.js again. A failure is recorded only when it is the
    // program's own answer (a reference compiler error or a Wasm trap); any other failure may be
    // the environment's, so it is returned without entering the recording.
    let sources = paths
        .iter()
        .map(|path| {
            (
                path.file_name()
                    .expect("a reference source is a file")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(path).expect("read a reference source"),
            )
        })
        .collect::<Vec<_>>();
    let identities = library_identities(libraries);
    let sources = sources
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .chain(
            identities
                .iter()
                .map(|(name, digest)| (name.as_str(), digest.as_str())),
        )
        .collect::<Vec<_>>();
    let unrecorded = RefCell::new(None);
    let files = recorded(target, "wasm-program", &sources, args, |_| {
        let outcome = run_live(target, work, paths, args, libraries)?;
        let recordable = match &outcome {
            Ok(_) => true,
            Err(error) => {
                error.starts_with("reference KLIB:")
                    || error.contains("RuntimeError: ")
                    || error.lines().any(|line| line.starts_with("error:"))
            }
        };
        if !recordable {
            *unrecorded.borrow_mut() = Some(outcome);
            return None;
        }
        Some(match outcome {
            Ok(stdout) => BTreeMap::from([(STDOUT.to_owned(), stdout.into_bytes())]),
            Err(error) => BTreeMap::from([(FAILURE.to_owned(), error.into_bytes())]),
        })
    });
    let Some(files) = files else {
        return unrecorded.into_inner();
    };
    let text = |name: &str| {
        files
            .get(name)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    };
    Some(match (text(STDOUT), text(FAILURE)) {
        (Some(stdout), None) => Ok(stdout),
        (None, Some(failure)) => Err(failure),
        other => panic!("a Kotlin/Wasm program recording holds stdout or a failure: {other:?}"),
    })
}

/// [`run_wasm_reference_program_with`] now, without consulting or writing a recording.
fn run_live(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    extra_libraries: &[&Path],
) -> Option<Result<String, String>> {
    let flag = match target {
        CompilationTarget::WasmJs => "-Xwasm-target=wasm-js",
        CompilationTarget::WasmWasi => "-Xwasm-target=wasm-wasi",
        other => panic!("{other:?} is not a Kotlin/Wasm target"),
    };
    // The directives are part of the recorded sources, so the recording key leaves out the
    // host-specific paths of the plugin and the runtime KLIBs they select.
    let (plugin_arguments, mut libraries) = directive_dependencies(target, paths);
    libraries.extend(extra_libraries.iter().map(|library| library.to_path_buf()));
    let mut library_arguments = args.to_vec();
    library_arguments.extend(plugin_arguments);
    if !libraries.is_empty() {
        library_arguments.extend(["-libraries".to_owned(), joined(&libraries)]);
    }
    let (library, klib) = run_reference(target, work, paths, &library_arguments, false)?;
    if library.status != 0 {
        return Some(Err(format!("reference KLIB: {}", library.stderr)));
    }
    let lib = krusty::toolchain::kotlinc_lib_dir()
        .expect("the kotlinc distribution is provisioned for every test run");
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
        .expect("the exact target's Kotlin stdlib is provisioned");
    let linked_libraries = joined(&[vec![stdlib], libraries].concat());
    let program = work.join("reference-program");
    let linked = Command::new(lib.with_file_name("bin").join("kotlinc-wasm"))
        .arg(flag)
        .arg("-Xir-produce-js")
        .arg("-libraries")
        .arg(linked_libraries)
        .arg(format!("-Xinclude={}", klib.display()))
        .arg("-ir-output-dir")
        .arg(&program)
        .args(["-ir-output-name", "reference"])
        .output()
        .expect("run the reference compiler");
    if !linked.status.success() {
        return Some(Err(format!(
            "reference program: {}",
            crate::reference_invocation_support::reference_stderr(&linked.stderr)
        )));
    }
    let run = Command::new("node")
        .arg("--no-warnings")
        .arg(program.join("reference.mjs"))
        .output()
        .expect("run Node.js");
    if !run.status.success() {
        return Some(Err(format!(
            "reference run: {}",
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}

/// The compiler plugin arguments and the runtime KLIBs the plugin directives of `paths` select,
/// such as atomicfu's for `// WITH_ATOMICFU`, as a Kotlin/Wasm build applies the plugin and links
/// its runtime.
fn directive_dependencies(
    target: CompilationTarget,
    paths: &[PathBuf],
) -> (Vec<String>, Vec<PathBuf>) {
    let mut arguments = Vec::new();
    let mut libraries = Vec::new();
    for path in paths {
        let source = std::fs::read_to_string(path).expect("read a reference source");
        for corpus in krusty::conformance::plugin_corpus::enabled_by(&source) {
            arguments.extend(
                corpus
                    .compiler_arguments(krusty::kotlin_version::environment_release(), target)
                    .unwrap_or_else(|reason| panic!("{reason}")),
            );
        }
        libraries.extend(
            krusty::toolchain::klib_libraries_for(&source, target)
                .unwrap_or_else(|reason| panic!("{reason}")),
        );
    }
    arguments.dedup();
    libraries.dedup();
    (arguments, libraries)
}

/// `libraries` as one `-libraries` value.
fn joined(libraries: &[PathBuf]) -> String {
    std::env::join_paths(libraries)
        .expect("join the KLIB paths")
        .into_string()
        .expect("UTF-8 KLIB paths")
}
