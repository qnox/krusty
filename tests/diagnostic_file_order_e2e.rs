//! With several source files, kotlinc lists a report by the files' paths, not by the order the
//! command line names them.

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use super::common;

/// The files in the order the command line names them. Sorted as path strings they read
/// `a-b.kt`, `a.kt`, `a/x.kt`, `a0.kt`, `b.kt`.
const FILES: [(&str, &str); 5] = [
    ("b.kt", "fun b(): String = 1\n"),
    ("a0.kt", "fun a0(): String = 1\n"),
    ("a/x.kt", "fun x(): String = 1\n"),
    ("a.kt", "fun a() = 1\n"),
    ("a-b.kt", "fun ab(): String = 1\n"),
];

/// Write [`FILES`] under `root` and return their spellings there.
fn write_files(root: &std::path::Path) -> Vec<String> {
    fs::create_dir_all(root.join("a")).expect("create a source directory");
    FILES
        .iter()
        .map(|(name, source)| {
            let path = root.join(name);
            fs::write(&path, source).expect("write a source");
            path.to_string_lossy().into_owned()
        })
        .collect()
}

/// The located diagnostics of a report, without their source excerpts.
fn located(report: &str) -> Vec<String> {
    report
        .lines()
        .filter(|line| line.contains(": error: ") || line.contains(": warning: "))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_report_lists_its_files_by_path() {
    // Recorded kotlinc diagnostics retain the source path, so keep it stable across processes.
    let root = std::path::Path::new("target/test-sources/diagnostic-file-order");
    let mut arguments = write_files(root);
    arguments.extend(
        [
            "-Xexplicit-api=warning",
            "-Xreport-all-warnings",
            "-d",
            "target/test-sources/diagnostic-file-order/out",
        ]
        .map(str::to_string),
    );
    let (status, reference) =
        common::kotlinc_compile(&arguments).expect("the reference compiler is available");
    let compiled = Command::new(common::krusty_binary())
        .args(&arguments)
        .output()
        .expect("run krusty");
    assert_eq!(compiled.status.code(), Some(status));
    let report = String::from_utf8(compiled.stderr).expect("diagnostics are UTF-8");
    assert_eq!(located(&report), located(&reference));
}

#[test]
fn a_native_report_lists_its_files_by_path() {
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return;
    };
    let scratch = common::scratch_dir().expect("allocate the sources' directory");
    let mut arguments: Vec<OsString> = write_files(&scratch)
        .into_iter()
        .map(OsString::from)
        .collect();
    // `z/../b.kt` is listed as `b.kt`.
    fs::create_dir_all(scratch.join("z")).expect("create a source directory");
    arguments[0] = scratch.join("z/../b.kt").into_os_string();
    let compiled = Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(&arguments)
        .arg("-o")
        .arg(scratch.join("app"))
        .output()
        .expect("run krusty kotlinc-native");
    let mut reference_arguments =
        crate::reference_recording_support::kotlin_native_program_arguments(&root);
    reference_arguments.append(&mut arguments);
    reference_arguments.extend(["-o".into(), scratch.join("reference").into_os_string()]);
    let reference = common::kotlin_native_server::kotlinc_native(&root, &reference_arguments);
    // The reference compiler server names a source relative to its own directory.
    let named_by_file = |report: &str| {
        let directory = format!("{}/", scratch.display());
        let checkout = format!("{}/", krusty::toolchain::checkout_root());
        let relative = directory.trim_start_matches(checkout.as_str());
        located(&report.replace(&directory, "").replace(relative, ""))
    };
    assert_eq!(compiled.status.code(), Some(reference.status));
    let report = String::from_utf8(compiled.stderr).expect("diagnostics are UTF-8");
    assert_eq!(named_by_file(&report), named_by_file(&reference.stderr));
    fs::remove_dir_all(&scratch).expect("remove the sources' directory");
}
