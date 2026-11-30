//! kotlinc names every unfilled required parameter beside an unknown argument name, in source
//! order, instead of stopping at the unknown name. An annotation's arguments map the same way.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const SOURCE: &str = "\
fun top(a: Int, b: Int, c: Int = 0): Int = a + b + c

class Holder(val a: Int, val b: String)

fun select(vararg values: Int, tail: Int): Int = tail

fun function() = top(z = 1)

fun constructor() = Holder(z = 1)

fun partial() = top(1, z = 2)

fun varargTail() = select(unknown = 1)

fun filled() = top(a = 1, b = 2, z = 3)

annotation class Tag(val a: Int, val b: String, val c: Int = 0)

@Tag(z = 1)
fun annotated() = 0
";

#[test]
fn an_unknown_argument_name_reports_every_unfilled_required_parameter_as_kotlinc_does() {
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("Named.kt", SOURCE)], std::slice::from_ref(&stdlib));
    assert_ne!(result.reference_code, 0, "kotlinc accepted the calls");
    assert_ne!(result.krusty_code, 0, "krusty accepted the calls");
    let observed = complete_errors(&result.krusty_stderr, true);
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(
        !expected.is_empty(),
        "kotlinc reported no error:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        observed, expected,
        "inspection diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}
