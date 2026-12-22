//! The exact Kotlin/Wasm reference compiler's program, run under Node.js, for an owning test that
//! compares a product program with what the reference target observes.

use krusty::compilation_target::CompilationTarget;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::reference_invocation_support::{run_reference, run_reference_live};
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
    run_wasm_reference_program_with_libraries(target, work, paths, args, &[])
}

/// Compile and link against the fixture-supplied KLIBs as well as directive dependencies. The
/// result for explicit archives is live because their bytes are not part of the source recording.
pub fn run_wasm_reference_program_with_libraries(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    libraries: &[PathBuf],
) -> Option<Result<String, String>> {
    run_wasm_reference_program_with_inputs(target, work, paths, args, libraries, None)
}

/// The same checked and linked program with an optional JavaScript host module imported before
/// its entry. The host's contents participate in the reference observation's identity.
pub fn run_wasm_reference_program_with_host(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    host: Option<&Path>,
) -> Option<Result<String, String>> {
    run_wasm_reference_program_with_inputs(target, work, paths, args, &[], host)
}

fn run_wasm_reference_program_with_inputs(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    libraries: &[PathBuf],
    host: Option<&Path>,
) -> Option<Result<String, String>> {
    if !libraries.is_empty() {
        return run_live(target, work, paths, args, libraries, host);
    }
    // The program and its run are recorded under the exact compiler identity like the KLIB they
    // link: a later run with the same sources and arguments replays the answer instead of starting
    // the reference compiler's JVM and Node.js again. A failure is recorded only when it is the
    // program's own answer (a reference compiler error or a Wasm trap); any other failure may be
    // the environment's, so it is returned without entering the recording.
    let mut sources = paths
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
    if let Some(host) = host {
        sources.push((
            host.file_name()
                .expect("a host source is a file")
                .to_string_lossy()
                .into_owned(),
            std::fs::read_to_string(host).expect("read the JavaScript host source"),
        ));
    }
    let sources = sources
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    let unrecorded = RefCell::new(None);
    let observation = if host.is_some() {
        "wasm-program-with-host"
    } else {
        "wasm-program"
    };
    let files = recorded(target, observation, &sources, args, |_| {
        let outcome = run_live(target, work, paths, args, libraries, host)?;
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

/// Compile, link and execute with explicit archives or the shared source recording.
fn run_live(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    archives: &[PathBuf],
    host: Option<&Path>,
) -> Option<Result<String, String>> {
    let flag = match target {
        CompilationTarget::WasmJs => "-Xwasm-target=wasm-js",
        CompilationTarget::WasmWasi => "-Xwasm-target=wasm-wasi",
        other => panic!("{other:?} is not a Kotlin/Wasm target"),
    };
    // The directives are part of the recorded sources, so the recording key leaves out the
    // host-specific paths of the plugin and the runtime KLIBs they select.
    let (plugin_arguments, mut libraries) = directive_dependencies(target, paths);
    libraries.extend_from_slice(archives);
    let mut library_arguments = args.to_vec();
    library_arguments.extend(plugin_arguments);
    if !libraries.is_empty() {
        library_arguments.extend(["-libraries".to_owned(), joined(&libraries)]);
    }
    let compile = if archives.is_empty() {
        run_reference
    } else {
        run_reference_live
    };
    let (library, klib) = compile(target, work, paths, &library_arguments, false)?;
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
    let run = run_wasm_program(&program.join("reference.mjs"), host);
    if !run.status.success() || (host.is_some() && !run.stderr.is_empty()) {
        return Some(Err(format!(
            "reference run: {}",
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}

/// Run an emitted Wasm loader through the same bounded reference-program runner, optionally
/// importing the JavaScript host's fixture before invoking the loader.
pub fn run_wasm_program(loader: &Path, host: Option<&Path>) -> std::process::Output {
    let mut command = Command::new("node");
    command.arg("--no-warnings");
    if let Some(host) = host {
        command.arg("--import").arg(host);
    }
    command.arg(loader);
    crate::reference_recording_support::run_program_bounded(command)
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
