//! `java.util.Map` and `java.util.Collection` keep the JDK methods that realize their Kotlin
//! properties. The properties themselves stay on the Kotlin faces and on the classes that inherit
//! them. Diagnostics are the complete kotlinc list, in order.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const BOX: &str = include_str!("box_regressions/javaCollectionFaceMethods.kt");

fn diagnostics(file: &str, source: &str) -> common::CompilerDiagnosticResult {
    let stdlib = common::stdlib_jar();
    common::compiler_diagnostics(&[(file, source)], std::slice::from_ref(&stdlib))
}

fn assert_same_diagnostics(file: &str, source: &str) {
    let result = diagnostics(file, source);
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert_eq!(
        observed.len(),
        expected.len(),
        "diagnostic count for {file}\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(
        observed, expected,
        "diagnostic mismatch for {file}\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

#[test]
fn java_collection_face_methods_run() {
    let reference = common::kotlinc_box_result(BOX);
    assert_eq!(reference, "OK", "kotlinc fixture must succeed");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            BOX,
            "JavaCollectionFaceMethods",
            &[stdlib],
            Some(jdk.as_path())
        ),
        reference
    );
}

#[test]
fn java_collection_face_calls_match_kotlinc() {
    assert_same_diagnostics("Accepted.kt", BOX);
}

#[test]
fn java_collection_face_rejections_match_kotlinc() {
    assert_same_diagnostics(
        "Rejected.kt",
        "fun mapSize(v: java.util.Map<String, String>) = v.size\n\
         fun mapKeys(v: java.util.Map<String, String>) = v.keys\n\
         fun mapValues(v: java.util.Map<String, String>) = v.values\n\
         fun mapEntries(v: java.util.Map<String, String>) = v.entries\n\
         fun collectionSize(v: java.util.Collection<String>) = v.size\n\
         fun listSize(v: java.util.List<String>) = v.size()\n\
         fun setSize(v: java.util.Set<String>) = v.size()\n",
    );
}

/// `Hashtable.size()` stays a function for `Dictionary.size()`'s sake, and the property `Map.size`
/// still hides it from a call on the Java class.
#[test]
fn a_size_method_over_a_java_superclass_is_still_hidden_by_the_property() {
    assert_same_diagnostics(
        "HashtableSize.kt",
        "fun a(p: java.util.Properties): Int = p.size() + p.size\n\
         fun b(p: java.util.Hashtable<String, String>): Int = p.size() + p.size\n",
    );
}
