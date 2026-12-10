//! A `getValue` spelling occupies the record-component getter slot before its shape is checked.
//!
//! `public record Box(int value) { public int getValue(int n) { return n; } }` therefore does not
//! publish the component accessor. `b.value` is the private field, and krusty reports the same
//! diagnostics as kotlinc 2.4.21.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

fn reported(stderr: &str, stdout: &str) -> Vec<ObservedError> {
    let mut diagnostics = errors(stderr);
    diagnostics.extend(errors(stdout));
    diagnostics
}

fn assert_same_diagnostics(result: &common::CompilerDiagnosticResult, expected: &[ObservedError]) {
    let kotlinc = errors(&result.reference_stderr);
    let krusty = reported(&result.krusty_stderr, &result.krusty_stdout);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(
        result.krusty_code, 1,
        "{}\n{}",
        result.krusty_stderr, result.krusty_stdout
    );
    assert_eq!(kotlinc, expected, "kotlinc diagnostics");
    assert_eq!(krusty.len(), kotlinc.len());
    assert_eq!(krusty, kotlinc);
}

#[test]
fn a_parameterized_get_method_leaves_the_private_record_field() {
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

    assert_same_diagnostics(
        &accepted,
        &[ObservedError {
            file: "Read.kt".to_string(),
            line: 1,
            column: 19,
            message: "cannot access 'field value: Int': it is private in 'Box'.".to_string(),
        }],
    );
    assert_same_diagnostics(
        &typed,
        &[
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
        ],
    );
}
