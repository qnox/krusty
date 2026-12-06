//! A member read after a safe-call equality stays resolved when another file's interface
//! delegation fails. The mouse program is the portable box case. The rejected sibling is
//! this test's fixture.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

const MOUSE: &str = include_str!("box_regressions/MouseEventPointAfterSafeCall.kt");
const DELEGATE: &str = include_str!("fixtures/mouse_event_point_after_safe_call/Delegate.kt");

#[test]
fn nullable_mouse_event_parameter_keeps_its_members_after_a_safe_call_equality() {
    let sources = [("Mouse.kt", MOUSE), ("Delegate.kt", DELEGATE)];
    let result = common::compiler_diagnostics(&sources, &[common::stdlib_jar()]);
    let krusty = diagnostics(&result.krusty_stderr, &result.krusty_stdout);
    let kotlinc = diagnostics(&result.reference_stderr, "");
    assert_eq!(
        krusty.len(),
        kotlinc.len(),
        "krusty:\n{krusty:#?}\nkotlinc:\n{kotlinc:#?}"
    );
    assert_eq!(krusty, kotlinc);
}

#[test]
fn nullable_mouse_event_parameter_runs_after_a_safe_call_equality() {
    assert_eq!(
        common::compile_and_run_box(
            MOUSE,
            "MouseEventPointAfterSafeCall",
            &[common::stdlib_jar()],
            None
        )
        .as_deref(),
        Some("OK")
    );
}

fn diagnostics(stderr: &str, stdout: &str) -> Vec<ObservedError> {
    let mut found = errors(stderr);
    found.extend(errors(stdout));
    found
}
