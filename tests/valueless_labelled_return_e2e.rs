//! A `return@label` without a value makes a lambda with an open result return `Unit`: its last
//! value is discarded on every path.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/valuelessLabelledReturnFromInlinedLambda.kt");
const STEM: &str = "ValuelessLabelledReturnFromInlinedLambda";

#[test]
fn valueless_labelled_return_makes_the_lambda_unit() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
}

#[test]
fn valueless_labelled_return_matches_kotlinc() {
    let class = format!("{STEM}Kt");
    common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, &class, &[common::stdlib_jar()])
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
}

#[test]
fn an_open_last_value_joins_the_valueless_exits_like_kotlinc() {
    let program = include_str!("box_regressions/valuelessLabelledReturnJoinedResult.kt");
    let stem = "ValuelessLabelledReturnJoinedResult";
    assert_eq!(common::expect_box_run_with_stdlib(program, stem), "OK");
    for class in [format!("{stem}Kt"), "Held".to_string(), "Token".to_string()] {
        common::byte_diff_against_kotlinc_cp(stem, program, &class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

// PLATFORM-SPECIFIC: compares JVM signatures only. The discarded `try` and `when` values are cast
// differently from kotlinc with or without a `return@label` beside them, so this program cannot join
// the byte-compared corpus yet.
const OPEN_BRANCHES: &str = r#"
inline fun <T> il(b: () -> T): T = b()
fun <T> id(t: T): T = t

fun tried(s: Boolean) = il { if (s) return@il; try { id(1) } catch (e: Exception) { 2 } }
fun picked(s: Boolean) = il { if (s) return@il; when { s -> id(1); else -> id("a") } }

fun box(): String {
    for (s in listOf(true, false)) {
        if (tried(s) != Unit) return "fail tried"
        if (picked(s) != Unit) return "fail picked"
    }
    return "OK"
}
"#;

/// The last value beside a valueless `return@label` is a `try` or `when` whose branches are still
/// open, so the lambda is `Any`.
#[test]
fn open_branches_join_the_valueless_exits_in_the_signature() {
    let program = OPEN_BRANCHES;
    let stem = "ValuelessLabelledReturnJoinedBranches";
    let class = format!("{stem}Kt");
    assert_eq!(common::expect_box_run_with_stdlib(program, stem), "OK");

    let dir = common::scratch_dir().expect("scratch directory");
    let (reference, ours) = (dir.join("reference"), dir.join("krusty"));
    std::fs::create_dir_all(&reference).unwrap();
    std::fs::create_dir_all(&ours).unwrap();
    let source = dir.join(format!("{stem}.kt"));
    std::fs::write(&source, program).unwrap();
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference.to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let classes = common::compile_in_process(
        program,
        stem,
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("krusty compiles the program");
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| *name == class)
        .expect("the file facade is emitted");
    std::fs::write(ours.join(format!("{class}.class")), bytes).unwrap();

    let signatures = |dir: &std::path::Path| {
        common::javap(&["-p", "-cp", &dir.to_string_lossy(), &class]).expect("javap")
    };
    assert_eq!(signatures(&ours), signatures(&reference));
}
