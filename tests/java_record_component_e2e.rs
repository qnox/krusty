//! A property read of a Java record component matches kotlinc 2.4.21.
//!
//! The component is a classfile `Record` fact. Its accessor is the property, so the read is
//! accepted and has the component's Kotlin type. A private component field is not the property.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

fn reported(stderr: &str, stdout: &str) -> Vec<ObservedError> {
    let mut diagnostics = errors(stderr);
    diagnostics.extend(errors(stdout));
    diagnostics
}

#[test]
fn java_record_component_property_read_matches_kotlinc() {
    let (java_dir, _) = common::javac_compile(
        &[(
            "Box.java".to_string(),
            "public record Box(int value) {}".to_string(),
        )],
        &[],
    )
    .expect("JDK javac must compile the record fixture");

    let accepted = common::compiler_diagnostics(
        &[("RecordComponent.kt", "fun f(b: Box) = b.value\n")],
        std::slice::from_ref(&java_dir),
    );
    let typed = common::compiler_diagnostics(
        &[(
            "RecordComponentType.kt",
            "fun f(b: Box): String = b.value\n",
        )],
        std::slice::from_ref(&java_dir),
    );
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }

    let accepted_kotlinc = errors(&accepted.reference_stderr);
    let accepted_krusty = reported(&accepted.krusty_stderr, &accepted.krusty_stdout);
    assert_eq!(accepted.reference_code, 0, "{}", accepted.reference_stderr);
    assert_eq!(
        accepted_kotlinc.len(),
        0,
        "kotlinc diagnostic count: {accepted_kotlinc:?}"
    );
    assert_eq!(accepted_kotlinc, Vec::<ObservedError>::new());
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

    let expected = vec![ObservedError {
        file: "RecordComponentType.kt".to_string(),
        line: 1,
        column: 25,
        message: "return type mismatch: expected 'String', actual 'Int'.".to_string(),
    }];
    let typed_kotlinc = errors(&typed.reference_stderr);
    let typed_krusty = reported(&typed.krusty_stderr, &typed.krusty_stdout);
    assert_eq!(typed.reference_code, 1, "{}", typed.reference_stderr);
    assert_eq!(typed_kotlinc.len(), expected.len());
    assert_eq!(
        typed_kotlinc, expected,
        "complete ordered kotlinc diagnostics"
    );
    assert_eq!(
        typed.krusty_code, 1,
        "{}\n{}",
        typed.krusty_stderr, typed.krusty_stdout
    );
    assert_eq!(typed_krusty.len(), expected.len());
    assert_eq!(
        typed_krusty, expected,
        "complete ordered krusty diagnostics"
    );
}
