//! kotlinc-native fails a call of a function whose type parameter has a primitive class bound after
//! an interface bound, whichever file of the module declares the function. krusty reports that one
//! failure while it is kotlinc-compatible, and compiles the program by default, as Native does.

use super::common;

const DECLARATION: &str = "\
fun <X> same(x: X): X where X : Comparable<Int>, X : Int = x\n";

const CALL: &str = "\
fun box(): String = if (same<Int>(41) == 41) \"OK\" else \"NOT_OK\"\n\
fun main() { print(box()) }\n";

const UNBOUNDED_DECLARATION: &str = "fun <X> same(x: X): X = x\n";

/// The result of compiling `files` with `krusty kotlinc-native` and `arguments`: whether it
/// succeeded, its diagnostics with the scratch directory elided, and what the program printed.
fn compile_and_run(
    files: &[(&str, &str)],
    arguments: &[&str],
) -> Option<(bool, String, Option<String>)> {
    let target = krusty_native::NativeTarget::host()?;
    if !krusty_native::can_link(target) {
        return None;
    }
    let work = common::scratch_dir().expect("allocate the Native fixture");
    let sources = files
        .iter()
        .map(|(name, source)| {
            let path = work.join(name);
            std::fs::write(&path, source).expect("write a Native source");
            path
        })
        .collect::<Vec<_>>();
    let result = std::process::Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(arguments)
        .args(&sources)
        .arg("-o")
        .arg(work.join("program"))
        .output()
        .expect("run krusty kotlinc-native");
    let diagnostics =
        String::from_utf8_lossy(&result.stderr).replace(work.to_string_lossy().as_ref(), "<work>");
    let printed = result.status.success().then(|| {
        let run = std::process::Command::new(work.join("program.kexe"))
            .output()
            .expect("run the krusty Native program");
        assert!(run.status.success(), "the program exits normally");
        let stdout = String::from_utf8(run.stdout).expect("box() answers text");
        match stdout.split_once(krusty::backend::BOX_RESULT_FRAME) {
            Some((_, answer)) => answer.to_string(),
            None => stdout,
        }
    });
    let _ = std::fs::remove_dir_all(&work);
    Some((result.status.success(), diagnostics, printed))
}

#[test]
fn a_call_of_a_function_declared_in_another_file_reports_the_native_failure() {
    let files = [("A.kt", DECLARATION), ("B.kt", CALL)];
    let compatible = krusty::kotlin_version::KOTLINC_COMPATIBLE;
    let Some((succeeded, diagnostics, _)) = compile_and_run(&files, &[compatible]) else {
        return;
    };
    assert!(!succeeded, "kotlinc-native fails this program");
    assert_eq!(
        diagnostics,
        "<work>/B.kt:1:1: error: backend Internal error: kotlinc-native fails lowering a call of \
         a function whose type parameter has a primitive class bound after an interface bound\n\
         fun box(): String = if (same<Int>(41) == 41) \"OK\" else \"NOT_OK\"\n^\n"
    );
}

#[test]
fn the_function_declared_in_another_file_compiles_by_default_and_once_the_defect_is_fixed() {
    let files = [("A.kt", DECLARATION), ("B.kt", CALL)];
    let compatible = krusty::kotlin_version::KOTLINC_COMPATIBLE;
    let fix = krusty::kotlin_version::QuirkKind::Defect
        .fix_argument()
        .expect("a defect flag");
    for arguments in [&[][..], &[compatible, fix][..]] {
        let Some((succeeded, diagnostics, printed)) = compile_and_run(&files, arguments) else {
            return;
        };
        assert!(
            succeeded,
            "krusty compiles the call under {arguments:?}:\n{diagnostics}"
        );
        assert_eq!(printed.as_deref(), Some("OK"), "{arguments:?}");
    }
}

#[test]
fn a_function_declared_in_another_file_without_the_bound_compiles() {
    let files = [("A.kt", UNBOUNDED_DECLARATION), ("B.kt", CALL)];
    let Some((succeeded, diagnostics, printed)) = compile_and_run(&files, &[]) else {
        return;
    };
    assert!(succeeded, "no bound, no failure:\n{diagnostics}");
    assert_eq!(printed.as_deref(), Some("OK"));
}
