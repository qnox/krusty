//! A source contract whose types cannot be published used to return from signature finalization
//! before annotation retention policies were registered. Checking a declared `@Retention` then
//! aborted, so the contract's diagnostics were never reported. Those diagnostics match kotlinc.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const SOURCE: &str = "\
import kotlin.contracts.*

@Retention(AnnotationRetention.BINARY)
annotation class Mark

@OptIn(ExperimentalContracts::class)
fun check(x: Any?) {
    contract { returns() implies (x is Missing) }
}
";

#[test]
fn a_declared_retention_survives_an_unpublishable_source_contract() {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("RetentionContract.kt", SOURCE)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.reference_code, 0, "kotlinc accepted the contract");
    assert_ne!(result.krusty_code, 0, "krusty accepted the contract");
    let observed = complete_errors(&result.krusty_stderr, true);
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(
        !expected.is_empty(),
        "kotlinc reported no error:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        observed.len(),
        expected.len(),
        "error count differs from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(
        observed, expected,
        "inspection diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}
