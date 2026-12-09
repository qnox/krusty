//! A when guard on `val parent = anchor?.parent` reads `anchor.prev` as a non-null
//! receiver. kotlinc 2.4.21 accepts that program and reports no diagnostics.

use super::common;

#[test]
fn a_when_guard_smart_casts_the_safe_call_receiver() {
    let source = include_str!("box_regressions/whenGuardPrevSibling.kt");
    let result = common::compiler_diagnostics(
        &[("whenGuardPrevSibling.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}\n--- kotlinc ---\n{}",
        result.reference_stderr
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "whenGuardPrevSibling",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}

/// `y is T` does not prove the safe-call receiver when `T` admits null. kotlinc 2.4.21
/// reports the unsafe call for an unbounded reified parameter, for `T : Any?`, and for `is T?`.
#[test]
fn a_nullable_reified_bound_does_not_smart_cast_the_safe_call_receiver() {
    let source = r#"
inline fun <reified T> unbounded(x: String?): Int {
    val y = x?.length
    return if (y is T) x.length else 0
}

inline fun <reified T : Any?> nullableBound(x: String?): Int {
    val y = x?.length
    return if (y is T) x.length else 0
}

inline fun <reified T> writtenNullable(x: String?): Int {
    val y = x?.length
    return if (y is T?) x.length else 0
}
"#;
    let result = common::compiler_diagnostics(
        &[("nullableReifiedBound.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}\n--- kotlinc ---\n{}",
        result.reference_stderr
    );
    assert_eq!(krusty_errors.len(), 3);
    assert_eq!(kotlinc_errors.len(), 3);
}

/// `T : Any` excludes null, so the same `is` still proves the receiver.
#[test]
fn a_non_null_reified_bound_smart_casts_the_safe_call_receiver() {
    let source = r#"
inline fun <reified T : Any> size(x: String?): Int {
    val y = x?.length
    return if (y is T) x.length else 0
}

fun box(): String {
    if (size<Int>(null) != 0) return "null"
    if (size<Int>("ab") != 2) return "len"
    return "OK"
}
"#;
    let result = common::compiler_diagnostics(
        &[("nonNullReifiedBound.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}\n--- kotlinc ---\n{}",
        result.reference_stderr
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "nonNullReifiedBound",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}

/// A non-null `as? T` result proves the receiver even when `T`'s bound admits null:
/// `null as? T` is null. kotlinc 2.4.21 accepts the read.
#[test]
fn a_non_null_safe_cast_smart_casts_the_safe_call_receiver() {
    let source = r#"
fun <T : Any?> size(x: String?): Int {
    val y = x?.length
    return if (y as? T != null) x.length else 0
}

fun box(): String {
    if (size<Int?>(null) != 0) return "null"
    if (size<Int?>("ab") != 2) return "len"
    return "OK"
}
"#;
    let result = common::compiler_diagnostics(
        &[("safeCastNullableBound.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}\n--- kotlinc ---\n{}",
        result.reference_stderr
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "safeCastNullableBound",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}
