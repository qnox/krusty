//! A default value takes its parameter's declared type only where kotlinc gives it one: constant
//! integer arithmetic that fits.

use super::common;
use super::diagnostics_parity_support::complete_errors;

#[test]
fn a_default_that_does_not_fit_reports_kotlincs_complete_diagnostics() {
    let source = "val n = 60\nfun a(v: Long = n * 1000) = v\nfun c(v: Byte = 60 * 1000) = v\n";
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("defaults.kt", source)], std::slice::from_ref(&stdlib));
    assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
    assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert_eq!(expected.len(), 2, "reference diagnostics for {source:?}");
    assert_eq!(
        observed, expected,
        "complete diagnostic mismatch for {source:?}"
    );
}
