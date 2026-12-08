//! An overload call whose candidates tie reports the ambiguity only when its arguments are
//! otherwise sound. An argument that is itself a generic call with a type variable nothing
//! constrains fails first: kotlinc reports that variable at the argument and no ambiguity.

use super::common;

fn compile(source: &str) -> common::CompilerDiagnosticResult {
    common::compiler_diagnostics(&[("Use.kt", source)], &[common::stdlib_jar()])
}

/// Both candidates accept whatever the open formal becomes, so the argument decides nothing.
#[test]
fn an_open_generic_argument_is_reported_instead_of_the_tied_overloads() {
    let result = compile(
        "fun <R : Any> Int.convert(): R = TODO()\n\
         fun pick(value: String): String = value\n\
         fun pick(value: Boolean): String = \"\"\n\
         fun use(): String = pick(0.convert())\n",
    );
    assert_eq!(result.reference_code, 1);
    result.assert_identical_stderr("an open generic argument under tied overloads");
}

/// Written type arguments fix the formal, so the tie is the only failure and it is reported.
#[test]
fn a_fixed_generic_argument_leaves_the_tied_overloads_reported() {
    let result = compile(
        "fun <R> make(): R = TODO()\n\
         fun pick(value: Number): String = \"\"\n\
         fun pick(value: Comparable<Int>): String = \"\"\n\
         fun use(): String = pick(make<Int>())\n",
    );
    assert_eq!(result.reference_code, 1);
    result.assert_identical_stderr("a fixed generic argument under tied overloads");
}
