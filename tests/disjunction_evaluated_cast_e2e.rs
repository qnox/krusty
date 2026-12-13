//! A definitely evaluated `as` on a disjunction still narrows after the condition.
//! kotlinc 2.4.21 accepts `if ((x as String).isEmpty() || flag) x.length` and rejects the
//! same read when the cast is only on the right of `||`.

use super::common;

#[test]
fn a_cast_on_the_left_of_or_smart_casts_after_the_condition() {
    let source = "\
fun kept(x: Any, flag: Boolean): Int {\n\
    if ((x as String).isEmpty() || flag) return x.length\n\
    return 0\n\
}\n\
";
    let result = common::compiler_diagnostics(
        &[("disjunctionEvaluatedCast.kt", source)],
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
}

#[test]
fn a_cast_only_on_the_right_of_or_does_not_smart_cast() {
    let source = "\
fun lost(x: Any, flag: Boolean): Int {\n\
    if (flag || (x as String).isEmpty()) return x.length\n\
    return 0\n\
}\n\
";
    let result = common::compiler_diagnostics(
        &[("disjunctionSkippedCast.kt", source)],
        &[common::stdlib_jar()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        krusty_errors, kotlinc_errors,
        "complete diagnostics\n{krusty_output}"
    );
    assert_eq!(krusty_errors.len(), 1);
    assert_eq!(kotlinc_errors.len(), 1);
}
