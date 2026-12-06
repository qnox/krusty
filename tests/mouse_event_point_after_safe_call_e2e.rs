//! A local override of `MouseAdapter.mouseClicked` keeps its parameter type when a sibling file's
//! interface delegation has no spelling sidecar. The true branch of `e?.button == BUTTON1` then
//! reads `e.point`, which kotlinc accepts.

use super::common;
use super::diagnostics_parity_support::{ObservedError, errors};

const MOUSE: &str = include_str!("box_regressions/MouseEventPointAfterSafeCall.kt");

const DELEGATE: &str = "\
private interface BridgeIndicatorBase : ProgressIndicatorEx{\n\
  var reporter:  RawProgressReporter\n\
}\n\
\n\
private class BridgeIndicator(val coroutineContext: CoroutineContext, private val isModalFlag: Boolean) : BridgeIndicatorBase by BridgeIndicatorEx(coroutineContext) {\n\
\n\
  override fun getModalityState(): ModalityState = coroutineContext.contextModality() ?: ModalityState.nonModal()\n\
\n\
  override fun isModal(): Boolean {\n\
    return isModalFlag\n\
  }\n\
}\n\
";

#[test]
fn nullable_mouse_event_parameter_keeps_its_members_after_a_safe_call_equality() {
    let result = common::compiler_diagnostics(
        &[("Mouse.kt", MOUSE), ("Delegate.kt", DELEGATE)],
        &[common::stdlib_jar(), common::jdk_modules()],
    );
    let krusty = file_errors(&result.krusty_stderr, &result.krusty_stdout, "Mouse.kt");
    let kotlinc = file_errors(&result.reference_stderr, "", "Mouse.kt");
    assert_eq!(krusty, kotlinc);
    assert_eq!(krusty.len(), 0, "mouse file diagnostics: {krusty:?}");
    assert!(
        errors(&result.krusty_stderr)
            .iter()
            .chain(errors(&result.krusty_stdout).iter())
            .all(|error| !error.message.contains("point")),
        "krusty reported point: {}",
        result.krusty_stderr
    );
}

#[test]
fn nullable_mouse_event_parameter_runs_after_a_safe_call_equality() {
    assert_eq!(
        common::compile_and_run_box(
            MOUSE,
            "MouseEventPointAfterSafeCall",
            &[common::stdlib_jar()],
            Some(common::jdk_modules().as_path()),
        )
        .as_deref(),
        Some("OK")
    );
}

fn file_errors(stderr: &str, stdout: &str, file: &str) -> Vec<ObservedError> {
    let mut found = errors(stderr);
    found.extend(errors(stdout));
    found.retain(|error| error.file == file);
    found
}
