//! kotlinc's `-Xheader-mode`: no checker runs, so only the diagnostics resolution itself reports
//! survive. `tests/kotlin_diagnostics_ledger_jvm_conformance.rs` compares the whole
//! `headerMode/*` corpus with kotlinc; these pin the rule on one program.

use super::common;

const PROGRAM: &str = "class E\nclass F : E {\n}\nval x: Missing = 1\n";

fn diagnostics(directive: &str) -> Vec<String> {
    common::front_end_diagnostics_located(
        &format!("{directive}{PROGRAM}"),
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
    )
}

#[test]
fn an_ordinary_compilation_reports_the_checker_diagnostic_and_the_unresolved_type() {
    assert_eq!(
        diagnostics(""),
        [
            "2:11: error: this type has a constructor, so it must be initialized here.",
            "4:8: error: unresolved reference 'Missing'.",
        ]
    );
}

#[test]
fn header_mode_keeps_only_what_resolution_reports() {
    assert_eq!(
        diagnostics("// HEADER_MODE\n"),
        ["5:8: error: unresolved reference 'Missing'."]
    );
}
