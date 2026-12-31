//! A Java method that overrides a mapped Kotlin collection declaration takes that declaration's
//! whole signature, its result included: `java.util.HashMap.get(Object)` overrides `Map<K, V>.get`,
//! so `HashMap<Int, Int>[k]` is `Int?`, not the platform type `Int!` of the Java declaration.
//! Each test compares the complete located diagnostics with kotlinc's.

use super::common;

fn compare(source: &str) -> common::CompilerDiagnosticResult {
    common::compiler_diagnostics_with_shared_args(
        &[("Main.kt", source)],
        &[common::stdlib_jar()],
        &[],
    )
}

#[test]
fn a_hash_map_read_is_nullable() {
    let result = compare("fun a(c: HashMap<Int, Int>, k: Int): Int = c[k]\n");
    common::expect_identical_rejection(&result, "HashMap read");
}

#[test]
fn a_linked_hash_map_read_is_nullable() {
    let result = compare("fun a(c: LinkedHashMap<Int, Int>, k: Int): Int = c[k]\n");
    common::expect_identical_rejection(&result, "LinkedHashMap read");
}

#[test]
fn a_java_util_hash_map_read_is_nullable() {
    let result = compare("fun a(c: java.util.HashMap<Int, Int>, k: Int): Int = c.get(k)\n");
    common::expect_identical_rejection(&result, "java.util.HashMap read");
}

#[test]
fn a_mutable_map_read_stays_nullable() {
    let result = compare("fun a(c: MutableMap<Int, Int>, k: Int): Int = c[k]\n");
    common::expect_identical_rejection(&result, "MutableMap read");
}

#[test]
fn a_nullable_read_is_accepted_where_null_is() {
    let result = compare("fun a(c: HashMap<Int, Int>, k: Int): Int? = c[k]\n");
    assert_eq!(
        (
            result.krusty_code,
            result.reference_code,
            common::compiler_errors(&result.krusty_stderr),
            common::compiler_errors(&result.reference_stderr),
        ),
        (0, 0, Vec::new(), Vec::new()),
        "krusty: {}\nkotlinc: {}",
        result.krusty_stderr,
        result.reference_stderr
    );
}
