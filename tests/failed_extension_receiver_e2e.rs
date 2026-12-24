//! An extension whose return type does not resolve stays callable.
//!
//! Signature finalization declines the header when the result type is unresolved. The receiver
//! still resolved, and kotlinc keeps the extension: the call is checked, and only the missing
//! result type is reported. Dropping the receiver makes the call an unresolved reference.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const UNRESOLVED_RESULT: &str = "\
class Tool
fun call(tool: Tool) = tool.run(\"x\")
fun Tool.run(input: String): Missing = input
";

const APPLIED_RESULT: &str = "\
class Tool
class Opts
suspend fun call(tool: Tool) = tool.runOnStdin(\"x\")
suspend fun Tool.runOnStdin(input: String, options: Opts = Opts()): Missing<String> = input
";

#[test]
fn an_unresolved_return_keeps_the_extension_callable() {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("Extension.kt", UNRESOLVED_RESULT)],
        std::slice::from_ref(&stdlib),
    );
    let krusty = complete_errors(&result.krusty_stderr, true);
    let reference = complete_errors(&result.reference_stderr, true);
    assert_ne!(result.reference_code, 0, "kotlinc accepted the extension");
    assert_ne!(result.krusty_code, 0, "krusty accepted the extension");
    assert_eq!(
        complete_errors(&result.krusty_stdout, false),
        [],
        "krusty wrote diagnostics to stdout:\n{}",
        result.krusty_stdout
    );
    assert_eq!(
        krusty, reference,
        "diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}

#[test]
fn an_unresolved_applied_return_keeps_a_defaulted_extension_callable() {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("Applied.kt", APPLIED_RESULT)],
        std::slice::from_ref(&stdlib),
    );
    let krusty = complete_errors(&result.krusty_stderr, true);
    let reference = complete_errors(&result.reference_stderr, true);
    assert_ne!(result.reference_code, 0, "kotlinc accepted the extension");
    assert_ne!(result.krusty_code, 0, "krusty accepted the extension");
    assert_eq!(
        krusty, reference,
        "diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}
