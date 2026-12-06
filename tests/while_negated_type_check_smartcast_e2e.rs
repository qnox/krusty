//! Exiting `while (e != null && e !is Header)` leaves the variable as `Header?`.
//! kotlinc 2.4.21 accepts that program and reports no diagnostics.

use super::common;

#[test]
fn a_while_negated_type_check_smart_casts_the_value_that_exits() {
    let source = include_str!("box_regressions/whileNegatedTypeCheckSmartCast.kt");
    let result = common::compiler_diagnostics(
        &[("whileNegatedTypeCheckSmartCast.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 0);
    assert_eq!(kotlinc_errors.len(), 0);
    let jdk = common::jdk_modules();
    assert_eq!(
        common::compile_and_run_box(
            source,
            "whileNegatedTypeCheckSmartCast",
            &[common::stdlib_jar()],
            Some(jdk.as_path()),
        ),
        Some("OK".to_string())
    );
}

/// `while (x !is String) { break }` does not make `x` a `String`. kotlinc 2.4.21 reports the
/// unresolved `length` reads and nothing else. A `continue`, a nested `break`, and a `do`/`while`
/// condition `break` still leave the outer value as `String`.
#[test]
fn a_break_does_not_smart_cast_the_value_that_exits_a_while() {
    let source = include_str!("box_regressions/whileBreakSkipsNegatedTypeCheck.kt");
    let rejected = "\
fun lengthAfterBreak(x: Any): Int {\n\
    while (x !is String) { break }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterLabeledBreak(x: Any): Int {\n\
    outer@ while (x !is String) {\n\
        while (true) { break@outer }\n\
    }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterNestedCondition(x: Any): Int {\n\
    while (x !is String) {\n\
        while (break) {}\n\
    }\n\
    return x.length\n\
}\n\
\n\
fun lengthAfterContinue(x: Any): Int {\n\
    while (x !is String) { continue }\n\
    return x.length\n\
}\n\
";
    let result = common::compiler_diagnostics(
        &[("whileBreakRejectsNegatedTypeCheck.kt", rejected)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 3);
    assert_eq!(kotlinc_errors.len(), 3);
    common::expect_box_ok_with_stdlib(source, "whileBreakSkipsNegatedTypeCheck");
    // kotlinc-native 2.4.21 answers `"1"` here, so the shared program does not assert it.
    let jvm_only = "\
fun afterBreak(x: Any): String {\n\
    while (x !is String) break\n\
    return (x as? String) ?: \"kept\"\n\
}\n\
\n\
fun box(): String {\n\
    if (afterBreak(1) != \"kept\") return \"break-other\"\n\
    if (afterBreak(\"hi\") != \"hi\") return \"break-string\"\n\
    return \"OK\"\n\
}\n\
";
    common::expect_box_ok_with_stdlib(jvm_only, "whileBreakKeepsNonStringOnJvm");
}
