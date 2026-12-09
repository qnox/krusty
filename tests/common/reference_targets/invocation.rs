//! The existing non-JVM reference compiler invocation, shared by recorded outcomes and imports.

use krusty::compilation_target::CompilationTarget;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Reference {
    pub status: i32,
    pub stderr: String,
}

/// Run the reference compiler now, without consulting or writing a recording.
pub fn run_live(
    target: CompilationTarget,
    work: &Path,
    paths: &[PathBuf],
    args: &[String],
    program: bool,
) -> Option<(Reference, PathBuf)> {
    let out = work.join("reference-out");
    // `-libraries` among the arguments of a KLIB compiler names KLIBs it reads after the standard
    // library; the compiler keeps only the last `-libraries` it is given, so they join its own.
    let (extra_libraries, own_arguments) = match target {
        CompilationTarget::Js | CompilationTarget::WasmJs | CompilationTarget::WasmWasi => {
            split_libraries(args)
        }
        _ => (Vec::new(), args.to_vec()),
    };
    let args = own_arguments.as_slice();
    let mut command = match target {
        CompilationTarget::Jvm => {
            panic!("the JVM reference compiler runs through `reference_compiler_run`")
        }
        CompilationTarget::Native => {
            let root = crate::reference_recording_support::kotlin_native_root()?;
            // A test-only feature in the arguments is admitted by a JVM property, which the
            // server's argument split hands to the compiler's own JVM.
            let mut arguments: Vec<OsString> =
                krusty::conformance::reference_jvm_properties(args.iter().map(String::as_str))
                    .into_iter()
                    .map(OsString::from)
                    .collect();
            if program {
                arguments.extend(
                    crate::reference_recording_support::kotlin_native_program_arguments(&root),
                );
                arguments.extend(["-p", "program", "-o"].map(OsString::from));
                arguments.push(work.join("program").into());
            } else {
                arguments.extend(["-p", "library", "-o"].map(OsString::from));
                arguments.push(out.clone().into());
            }
            arguments.extend(args.iter().map(OsString::from));
            arguments.extend(paths.iter().map(OsString::from));
            let compile = crate::common::kotlin_native_server::kotlinc_native(&root, &arguments);
            return Some((
                Reference {
                    status: compile.status,
                    stderr: compile.stderr,
                },
                out,
            ));
        }
        CompilationTarget::Js | CompilationTarget::WasmJs | CompilationTarget::WasmWasi => {
            assert!(
                !program,
                "only Kotlin/Native programs are run by this oracle"
            );
            let lib = krusty::toolchain::kotlinc_lib_dir()
                .expect("the kotlinc distribution is provisioned for every test run");
            let bin = lib.with_file_name("bin");
            let (compiler, flags): (_, &[&str]) = match target {
                CompilationTarget::Js => ("kotlinc-js", &[]),
                CompilationTarget::WasmJs => ("kotlinc-wasm", &["-Xwasm-target=wasm-js"]),
                _ => ("kotlinc-wasm", &["-Xwasm-target=wasm-wasi"]),
            };
            let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
                .expect("the exact target's Kotlin stdlib is provisioned");
            let libraries = std::env::join_paths(
                std::iter::once(stdlib.into_os_string()).chain(
                    extra_libraries
                        .iter()
                        .flat_map(std::env::split_paths)
                        .map(PathBuf::into_os_string),
                ),
            )
            .expect("join the KLIB paths");
            let mut command = Command::new(bin.join(compiler));
            command
                .args(flags)
                .args(["-Xir-produce-klib-dir", "-libraries"])
                .arg(libraries)
                .arg("-ir-output-dir")
                .arg(&out)
                .args(["-ir-output-name", "reference"]);
            command
        }
    };
    // The launcher reads `JAVA_OPTS`: a test-only feature in the arguments is admitted by the same
    // JVM property the JVM reference server runs under.
    let properties = krusty::conformance::reference_jvm_properties(args.iter().map(String::as_str));
    if !properties.is_empty() {
        let mut options = std::env::var("JAVA_OPTS").unwrap_or_default();
        for property in &properties {
            options.push(' ');
            options.push_str(property);
        }
        command.env("JAVA_OPTS", options.trim_start());
    }
    let output = command
        .args(args)
        .args(paths)
        .output()
        .expect("run the reference compiler");
    Some((
        Reference {
            status: output.status.code().unwrap_or(-1),
            stderr: reference_stderr(&output.stderr),
        },
        out,
    ))
}

/// What a reference compiler printed on stderr, without the lines its JVM prints on its own when
/// the host exports `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS` or `JDK_JAVA_OPTIONS`: those are the
/// machine's, not the compiler's, and must not reach a comparison.
pub fn reference_stderr(bytes: &[u8]) -> String {
    const BANNERS: [&str; 3] = [
        "Picked up JAVA_TOOL_OPTIONS:",
        "Picked up _JAVA_OPTIONS:",
        "NOTE: Picked up JDK_JAVA_OPTIONS:",
    ];
    String::from_utf8_lossy(bytes)
        .split_inclusive('\n')
        .filter(|line| !BANNERS.iter().any(|banner| line.starts_with(banner)))
        .collect()
}

/// The `-libraries` values among `args`, and the other arguments in order.
fn split_libraries(args: &[String]) -> (Vec<String>, Vec<String>) {
    let mut libraries = Vec::new();
    let mut rest = Vec::with_capacity(args.len());
    let mut arguments = args.iter();
    while let Some(argument) = arguments.next() {
        if argument == "-libraries" {
            libraries.push(
                arguments
                    .next()
                    .expect("`-libraries` names its KLIBs")
                    .clone(),
            );
        } else {
            rest.push(argument.clone());
        }
    }
    (libraries, rest)
}

#[cfg(test)]
mod tests {
    use super::reference_stderr;

    #[test]
    fn jvm_option_banners_are_not_the_reference_output() {
        let raw = b"Picked up JAVA_TOOL_OPTIONS: -Dx=1\nPicked up _JAVA_OPTIONS: -Dy=2\n\
NOTE: Picked up JDK_JAVA_OPTIONS: -Dz=3\nerror: boom\nnot Picked up JAVA_TOOL_OPTIONS: kept\n";
        assert_eq!(
            reference_stderr(raw),
            "error: boom\nnot Picked up JAVA_TOOL_OPTIONS: kept\n"
        );
    }
}
