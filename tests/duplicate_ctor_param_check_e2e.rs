//! Duplicate primary-constructor parameter names are illegal (kotlinc: `REDECLARATION`). The
//! parameter side is reported by the declaration-conflict grouping pass; the property side of a
//! `val`/`var` parameter is reported by the member-property check with a bare name until it
//! lists its group like kotlinc.

use super::common;
use super::diagnostics_parity_support::complete_errors;

fn diags(src: &str) -> Vec<String> {
    common::front_end_diagnostics_with_stdlib(src)
}

/// The errors krusty's compiler reports for `src`, as `line:column message`.
fn compiler_errors(src: &str) -> Vec<String> {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Conflicts.kt", src)],
        &[common::stdlib_jar()],
        &[],
    );
    complete_errors(&result.krusty_stderr, true)
        .into_iter()
        .map(|error| format!("{}:{} {}", error.line, error.column, error.message))
        .collect()
}

fn assert_rejected(src: &str, expected: &[&str]) {
    assert_eq!(compiler_errors(src), expected, "src: {src}");
}

fn assert_accepts(src: &str) {
    let d = diags(src);
    assert!(d.is_empty(), "unexpected diagnostics: {d:?}\nsrc: {src}");
}

#[test]
fn two_val_params_same_name() {
    assert_rejected(
        "class C(val x: Int, val x: Int)",
        &[
            "1:13 conflicting declarations: x",
            "1:13 conflicting declarations:\nx: Int\nx: Int",
            "1:25 conflicting declarations: x",
            "1:25 conflicting declarations:\nx: Int\nx: Int",
        ],
    );
}

#[test]
fn val_and_plain_same_name() {
    assert_rejected(
        "class C(val x: Int, x: Int)",
        &[
            "1:13 conflicting declarations:\nx: Int\nx: Int",
            "1:21 conflicting declarations:\nx: Int\nx: Int",
        ],
    );
}

#[test]
fn dup_among_three() {
    assert_rejected(
        "class C(val a: Int, val b: Int, val a: String)",
        &[
            "1:13 conflicting declarations: a",
            "1:13 conflicting declarations:\na: Int\na: String",
            "1:37 conflicting declarations: a",
            "1:37 conflicting declarations:\na: Int\na: String",
        ],
    );
}

#[test]
fn distinct_params_ok() {
    assert_accepts("class C(val x: Int, val y: Int)");
}

#[test]
fn data_class_ok() {
    assert_accepts("data class P(val x: Int, val y: Int, val z: Int)");
}

#[test]
fn single_param_ok() {
    assert_accepts("class C(val x: Int)");
}

#[test]
fn no_primary_ctor_ok() {
    assert_accepts("class C");
}
