//! kotlinc's `-Xheader-mode`: no FIR diagnostic is collected. `tests/kotlin_diagnostics_ledger_jvm_conformance.rs` compares the whole
//! `headerMode/*` corpus with kotlinc; these pin the rule on one program, against kotlinc.

use super::common;

const PROGRAM: &str = "open class E\nclass F : E {\n}\n";

/// Both compilers' errors for `PROGRAM`, which must be the same. krusty reads the mode from the
/// `// HEADER_MODE` directive; kotlinc receives `-Xheader-mode` when `header_mode` is set.
fn errors(header_mode: bool) -> Vec<String> {
    let directive = if header_mode { "// HEADER_MODE\n" } else { "" };
    let source = format!("{directive}{PROGRAM}");
    let reference_args: &[String] = if header_mode {
        &["-Xheader-mode".to_string()]
    } else {
        &[]
    };
    let result = common::compiler_diagnostics_with_reference_args(
        &[("HeaderMode.kt", &source)],
        &[common::stdlib_jar()],
        reference_args,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = common::compiler_errors(&krusty_output);
    let kotlinc = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty, kotlinc, "krusty output:\n{krusty_output}");
    kotlinc
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect()
}

#[test]
fn an_ordinary_compilation_reports_the_checker_diagnostic() {
    assert_eq!(
        errors(false),
        ["2:11: this type has a constructor, so it must be initialized here."]
    );
}

#[test]
fn header_mode_collects_no_fir_diagnostic() {
    assert_eq!(errors(true), Vec::<String>::new());
}
