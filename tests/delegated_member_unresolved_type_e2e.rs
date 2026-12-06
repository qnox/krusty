//! An interface member whose return type does not resolve, delegated with `by`.
//!
//! `StoreBridge` implements `Store` by delegation. `StoreImpl`, in another file, is a concrete
//! object extending that bridge. kotlinc 2.4.21 reports only the unresolved type. The delegation
//! still implements the member, so the object is not also rejected as missing it. Declaring the
//! return type makes both compilers accept the object.

use super::common;

const IMPL: &str = "object StoreImpl : StoreBridge(StoreImpl)\n";

const UNRESOLVED_FUNCTION: &str = "\
interface Store {\n    \
fun get(name: String): Missing?\n\
}\n\
abstract class StoreBridge(val store: Store) : Store by store\n";

const UNRESOLVED_PROPERTY: &str = "\
interface Store {\n    \
val item: Missing?\n\
}\n\
abstract class StoreBridge(val store: Store) : Store by store\n";

const RESOLVED_FUNCTION: &str = "\
interface Store {\n    \
fun get(name: String): String?\n\
}\n\
abstract class StoreBridge(val store: Store) : Store by store\n";

fn assert_reference_is_2_4_21() {
    assert_eq!(
        krusty::kotlin_version::environment_release(),
        krusty::kotlin_version::KotlinVersion::V2_4_21
    );
}

/// Complete diagnostics of one stream: file, line, column, message, and continuation lines, in
/// emission order. Source excerpts and carets are not part of the diagnostic.
fn complete_diagnostics(output: &str) -> Vec<String> {
    common::rendered_error_blocks(output, true)
}

fn assert_same_diagnostics(tag: &str, iface: &str, expected: &[&str]) {
    assert_reference_is_2_4_21();
    let result = common::compiler_diagnostics(
        &[("iface.kt", iface), ("impl.kt", IMPL)],
        &[common::stdlib_jar()],
    );
    let reference = complete_diagnostics(&result.reference_stderr);
    let krusty = complete_diagnostics(&result.krusty_stderr);
    let stdout = complete_diagnostics(&result.krusty_stdout);
    assert_eq!(
        result.reference_code, 1,
        "{tag}: kotlinc exited {} rather than rejecting:\n{}",
        result.reference_code, result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 1,
        "{tag}: krusty exited {} rather than rejecting:\n{}{}",
        result.krusty_code, result.krusty_stdout, result.krusty_stderr
    );
    assert!(
        stdout.is_empty(),
        "{tag}: krusty printed {} diagnostics on stdout: {stdout:?}\n{}",
        stdout.len(),
        result.krusty_stdout
    );
    assert!(
        result.krusty_stdout.is_empty(),
        "{tag}: krusty stdout is not empty:\n{}",
        result.krusty_stdout
    );
    assert_eq!(
        reference.len(),
        expected.len(),
        "{tag}: kotlinc reported {} diagnostics, expected {}:\n{}",
        reference.len(),
        expected.len(),
        result.reference_stderr
    );
    assert_eq!(
        krusty.len(),
        expected.len(),
        "{tag}: krusty reported {} diagnostics, expected {}:\n{}{}",
        krusty.len(),
        expected.len(),
        result.krusty_stdout,
        result.krusty_stderr
    );
    assert_eq!(
        reference, expected,
        "{tag}: kotlinc diagnostics differ from kotlinc 2.4.21:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        krusty, reference,
        "{tag}: diagnostics differ.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}

#[test]
fn a_delegated_function_with_an_unresolved_return_type_reports_only_that_type() {
    assert_same_diagnostics(
        "delegated function",
        UNRESOLVED_FUNCTION,
        &["iface.kt:2:28: unresolved reference 'Missing'."],
    );
}

#[test]
fn a_delegated_property_with_an_unresolved_type_reports_only_that_type() {
    assert_same_diagnostics(
        "delegated property",
        UNRESOLVED_PROPERTY,
        &["iface.kt:2:15: unresolved reference 'Missing'."],
    );
}

/// The same object, once the return type resolves. Both compilers accept it.
#[test]
fn a_delegated_function_with_a_resolved_return_type_is_accepted() {
    assert_reference_is_2_4_21();
    let result = common::compiler_diagnostics(
        &[("iface.kt", RESOLVED_FUNCTION), ("impl.kt", IMPL)],
        &[common::stdlib_jar()],
    );
    let reference = complete_diagnostics(&result.reference_stderr);
    let krusty = complete_diagnostics(&result.krusty_stderr);
    let stdout = complete_diagnostics(&result.krusty_stdout);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected a resolved delegated member:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "krusty rejected a resolved delegated member:\n{}{}",
        result.krusty_stdout, result.krusty_stderr
    );
    assert!(
        reference.is_empty(),
        "kotlinc reported {} diagnostics: {reference:?}",
        reference.len()
    );
    assert!(
        krusty.is_empty(),
        "krusty reported {} diagnostics: {krusty:?}\n{}",
        krusty.len(),
        result.krusty_stderr
    );
    assert!(
        stdout.is_empty(),
        "krusty printed {} diagnostics on stdout: {stdout:?}\n{}",
        stdout.len(),
        result.krusty_stdout
    );
    assert_eq!(krusty.len(), reference.len());
    assert_eq!(krusty, reference);
}
