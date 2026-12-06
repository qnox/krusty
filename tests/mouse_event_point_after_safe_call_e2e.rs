//! `e.point` after `e?.button == MouseEvent.BUTTON1` stays resolved when another file's interface
//! delegation fails. A vararg parameter keeps the array type its signature already recorded.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

const PROGRAM: &str = include_str!("box_regressions/MouseEventPointAfterSafeCall.kt");

#[test]
fn nullable_mouse_event_parameter_keeps_its_members_after_a_safe_call_equality() {
    let (kotlin, java) =
        krusty::conformance::split_files(PROGRAM).expect("split the regression program");
    assert!(java.is_empty(), "the regression has no Java sources");
    let owned = kotlin
        .iter()
        .map(|(name, source)| (format!("{name}.kt"), source.clone()))
        .collect::<Vec<_>>();
    let sources = owned
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let result =
        common::compiler_diagnostics(&sources, &[common::stdlib_jar(), common::jdk_modules()]);
    let krusty = diagnostics(&result.krusty_stderr, &result.krusty_stdout);
    let kotlinc = diagnostics(&result.reference_stderr, "");
    assert_eq!(
        krusty.len(),
        kotlinc.len(),
        "krusty:\n{krusty:#?}\nkotlinc:\n{kotlinc:#?}"
    );
    assert_eq!(krusty, kotlinc);
}

fn diagnostics(stderr: &str, stdout: &str) -> Vec<ObservedError> {
    let mut found = errors(stderr);
    found.extend(errors(stdout));
    found
}
