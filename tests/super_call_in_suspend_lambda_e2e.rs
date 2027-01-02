//! A `super` call written in a lambda that becomes a class is outside the class it names, so it
//! goes through that class's accessor, as kotlinc's does.

use std::path::Path;

use super::common;

const PROGRAM: &str = include_str!("box_regressions/superCallInSuspendLambda.kt");

#[test]
fn a_super_call_in_a_suspend_lambda_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "superCallInSuspendLambda",
        PROGRAM,
        &[
            "Base",
            "Base$read$1",
            "Derived",
            "Derived$read$suspending$1",
            "Derived$nested$outer$1",
            "Plain",
        ],
    );
}

/// Under `-Xlambdas=class` an ordinary lambda is a class too.
#[test]
fn a_super_call_in_a_class_lambda_matches_kotlinc() {
    let work = common::scratch_dir().expect("scratch directory");
    let source = work.join("A.kt");
    std::fs::write(&source, PROGRAM).expect("write the program");
    let reference = work.join("kotlinc");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-Xlambdas=class".to_string(),
        source.to_string_lossy().into_owned(),
    ])
    .expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc rejected the program: {stderr}");
    let ours = work.join("krusty");
    let output = std::process::Command::new(common::krusty_binary())
        .arg("-d")
        .arg(&ours)
        .args(["-Xlambdas=class", "-classpath"])
        .arg(common::stdlib_jar())
        .arg(&source)
        .output()
        .expect("run krusty");
    assert!(
        output.status.success(),
        "krusty rejected the program: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for class in [
        "Derived",
        "Derived$nested$outer$1$inner$1",
        "Plain",
        "Plain$direct$read$1",
    ] {
        let read = |root: &Path| std::fs::read(root.join(format!("{class}.class")));
        assert!(
            read(&reference).expect("kotlinc's class") == read(&ours).expect("krusty's class"),
            "{class} differs from kotlinc's"
        );
    }
    let _ = std::fs::remove_dir_all(work);
}
