//! Constructor-only captures of local delegated properties must stay constructor parameters
//! without backing fields, and nested objects/lambdas/local functions in constructor code must
//! read the constructor parameter identically to kotlinc.

use super::common;

fn assert_matches_kotlinc_and_runs_ok(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    assert_eq!(
        common::compile_and_run_files_with_stdlib(sources).as_deref(),
        Some("OK")
    );
}

#[test]
fn constructor_only_local_delegate_captures_match_kotlinc_byte_for_byte() {
    assert_matches_kotlinc_and_runs_ok(&[(
        "Main.kt",
        include_str!("box_regressions/localDelegateConstructorCapture.kt"),
    )]);
}
