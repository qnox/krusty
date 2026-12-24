//! Duplicate function parameter names are illegal (kotlinc: `REDECLARATION`, reported on every
//! parameter of the group). Covers the parameter-name check of top-level functions.

use super::common;

fn diags(src: &str) -> Vec<String> {
    common::front_end_diagnostics(src, &[], None)
}

fn assert_rejected(src: &str, declarations: &[&str]) {
    let message = format!("conflicting declarations:\n{}", declarations.join("\n"));
    let expected: Vec<String> = declarations.iter().map(|_| message.clone()).collect();
    assert_eq!(diags(src), expected, "src: {src}");
}

fn assert_accepts(src: &str) {
    let d = diags(src);
    assert!(
        d.is_empty(),
        "unexpected duplicate-parameter diagnostic: {d:?}\nsrc: {src}"
    );
}

#[test]
fn two_params_same_name() {
    assert_rejected(
        "fun f(x: Int, x: Int): Int { return x }",
        &["x: Int", "x: Int"],
    );
}

#[test]
fn three_params_one_dup() {
    assert_rejected(
        "fun f(a: Int, b: Int, a: String) {}",
        &["a: Int", "a: String"],
    );
}

#[test]
fn dup_among_many() {
    assert_rejected(
        "fun f(p: Int, q: Int, r: Int, q: Int) {}",
        &["q: Int", "q: Int"],
    );
}

#[test]
fn distinct_params_ok() {
    assert_accepts("fun f(x: Int, y: Int, z: Int): Int { return x + y + z }");
}

#[test]
fn single_param_ok() {
    assert_accepts("fun f(x: Int): Int { return x }");
}

#[test]
fn no_params_ok() {
    assert_accepts("fun f(): Int { return 0 }");
}

#[test]
fn same_name_different_functions_ok() {
    // The same name in two SEPARATE functions is fine — the check is per-function.
    assert_accepts("fun f(x: Int): Int { return x }\nfun g(x: Int): Int { return x }");
}
