//! kotlinc-native does not start a program in a `suspend fun main`, and neither does krusty.

use std::path::{Path, PathBuf};

use krusty_native::{compile_native, NativeCompileError, NativeCompileOptions, NativeSource};

use super::common;

const REJECTION: &str = "error: entry point can not be a suspend function.";

const PARAMETERLESS: &str = "suspend fun main() {\n    println(\"OK\")\n}\n";

const WITH_ARGUMENTS: &str = "suspend fun main(args: Array<String>) {\n    println(args.size)\n}\n";

fn program(name: &str, source: &str) -> PathBuf {
    let work = common::scratch_dir()
        .expect("a scratch directory")
        .join(name);
    std::fs::create_dir_all(&work).expect("create the program's directory");
    let file = work.join("Main.kt");
    std::fs::write(&file, source).expect("write the program");
    file
}

/// What krusty's native compiler reports for `source`, or `None` where this host builds no program.
fn krusty_report(source: &Path) -> Option<NativeCompileError> {
    let target =
        krusty_native::NativeTarget::host().filter(|&target| krusty_native::can_link(target))?;
    krusty::toolchain::kotlin_stdlib_klib(krusty::compilation_target::CompilationTarget::Native)?;
    let mut options =
        NativeCompileOptions::new(vec![NativeSource::plain(source.to_path_buf())], target);
    options.output = Some(source.with_extension("kexe"));
    Some(compile_native(&options).expect_err("a suspend entry point starts no program"))
}

/// The errors the reference kotlinc-native reports for `source`, or `None` without one.
fn kotlinc_native_errors(source: &Path) -> Option<Vec<String>> {
    let root = krusty::toolchain::environment_kotlin_native_distribution()?;
    let mut arguments = crate::reference_recording_support::kotlin_native_program_arguments(&root);
    arguments.extend([
        source.as_os_str().to_owned(),
        "-o".into(),
        source.with_extension("reference").into_os_string(),
    ]);
    let reference = common::kotlin_native_server::kotlinc_native(&root, &arguments);
    assert_ne!(reference.status, 0, "kotlinc-native built the program");
    Some(
        reference
            .stderr
            .lines()
            .filter(|line| line.contains("error:"))
            .map(str::to_owned)
            .collect(),
    )
}

#[test]
fn a_suspend_main_starts_no_native_program() {
    for (name, source) in [
        ("parameterless", PARAMETERLESS),
        ("with_arguments", WITH_ARGUMENTS),
    ] {
        let source = program(name, source);
        if let Some(errors) = kotlinc_native_errors(&source) {
            assert_eq!(errors, [REJECTION], "{name}");
        }
        if let Some(report) = krusty_report(&source) {
            assert_eq!(
                report,
                NativeCompileError::Diagnostics(format!("{REJECTION}\n")),
                "{name}"
            );
        }
    }
}
