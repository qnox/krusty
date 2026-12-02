//! A parameterized `getValue` is not a bean getter, so it does not hide a Java record component.
//!
//! `public record Box(int value) { public int getValue(int n) { return n; } }` still exposes
//! `b.value` as the component, type `Int`. Only a zero-parameter, non-void `getValue()` takes
//! precedence. kotlinc 2.4.21 still reports the private field for this source: any `getValue`
//! spelling occupies the getter slot before the parameter list is checked.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

fn reported(stderr: &str, stdout: &str) -> Vec<ObservedError> {
    let mut diagnostics = errors(stderr);
    diagnostics.extend(errors(stdout));
    diagnostics
}

#[test]
fn a_parameterized_get_method_does_not_hide_the_record_component() {
    let (java_dir, _) = common::javac_compile(
        &[(
            "Box.java".to_string(),
            "public record Box(int value) {\n    public int getValue(int n) { return n; }\n}\n"
                .to_string(),
        )],
        &[],
    )
    .expect("JDK javac must compile the record fixture");

    let accepted = common::compiler_diagnostics(
        &[("Read.kt", "fun f(b: Box) = b.value\n")],
        std::slice::from_ref(&java_dir),
    );
    let typed = common::compiler_diagnostics(
        &[("Type.kt", "fun f(b: Box): String = b.value\n")],
        std::slice::from_ref(&java_dir),
    );
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }

    let kotlinc_accepted = vec![ObservedError {
        file: "Read.kt".to_string(),
        line: 1,
        column: 19,
        message: "cannot access 'field value: Int': it is private in 'Box'.".to_string(),
    }];
    let accepted_kotlinc = errors(&accepted.reference_stderr);
    let accepted_krusty = reported(&accepted.krusty_stderr, &accepted.krusty_stdout);
    assert_eq!(accepted.reference_code, 1, "{}", accepted.reference_stderr);
    assert_eq!(accepted_kotlinc.len(), kotlinc_accepted.len());
    assert_eq!(
        accepted_kotlinc, kotlinc_accepted,
        "complete ordered kotlinc diagnostics"
    );
    assert_eq!(
        accepted.krusty_code, 0,
        "{}\n{}",
        accepted.krusty_stderr, accepted.krusty_stdout
    );
    assert_eq!(
        accepted_krusty.len(),
        0,
        "krusty diagnostic count: {accepted_krusty:?}"
    );
    assert_eq!(accepted_krusty, Vec::<ObservedError>::new());

    let kotlinc_typed = vec![
        ObservedError {
            file: "Type.kt".to_string(),
            line: 1,
            column: 25,
            message: "return type mismatch: expected 'String', actual 'Int'.".to_string(),
        },
        ObservedError {
            file: "Type.kt".to_string(),
            line: 1,
            column: 27,
            message: "cannot access 'field value: Int': it is private in 'Box'.".to_string(),
        },
    ];
    let krusty_typed = vec![ObservedError {
        file: "Type.kt".to_string(),
        line: 1,
        column: 25,
        message: "return type mismatch: expected 'String', actual 'Int'.".to_string(),
    }];
    let typed_kotlinc = errors(&typed.reference_stderr);
    let typed_krusty = reported(&typed.krusty_stderr, &typed.krusty_stdout);
    assert_eq!(typed.reference_code, 1, "{}", typed.reference_stderr);
    assert_eq!(typed_kotlinc.len(), kotlinc_typed.len());
    assert_eq!(
        typed_kotlinc, kotlinc_typed,
        "complete ordered kotlinc diagnostics"
    );
    assert_eq!(
        typed.krusty_code, 1,
        "{}\n{}",
        typed.krusty_stderr, typed.krusty_stdout
    );
    assert_eq!(typed_krusty.len(), krusty_typed.len());
    assert_eq!(
        typed_krusty, krusty_typed,
        "complete ordered krusty diagnostics"
    );
}
