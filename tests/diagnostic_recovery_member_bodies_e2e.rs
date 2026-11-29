//! A header error in one file does not stop kotlinc from checking the bodies of the other files:
//! it still reports the errors inside a nested and an inner class's members, as it does for a
//! top-level function's body.

use super::common;
use super::diagnostics_parity_support::{errors, ObservedError};

#[test]
fn a_header_error_elsewhere_keeps_nested_and_inner_member_bodies_checked() {
    const HEADER: &str = "fun __() {}\n";
    const BODIES: &str = "class Outer<E> {\n\
                          \x20   class Nested {\n\
                          \x20       fun nested() { val s: String = 1 }\n\
                          \x20   }\n\
                          \x20   inner class Inner {\n\
                          \x20       fun take(e: E) {}\n\
                          \x20       fun inner() { take(1) }\n\
                          \x20   }\n\
                          \x20   fun member() { val s: String = 2 }\n\
                          }\n\
                          fun topLevel() { val s: String = 3 }\n";
    let result = common::compiler_diagnostics(&[("Bodies.kt", BODIES), ("Header.kt", HEADER)], &[]);
    let error = |file: &str, line, column, message: &str| ObservedError {
        file: file.to_string(),
        line,
        column,
        message: message.to_string(),
    };
    let expected = vec![
        error(
            "Bodies.kt",
            3,
            38,
            "initializer type mismatch: expected 'String', actual 'Int'.",
        ),
        error(
            "Bodies.kt",
            7,
            28,
            "argument type mismatch: actual type is 'Int', but 'E (of class Outer<E>)' was expected.",
        ),
        error(
            "Bodies.kt",
            9,
            34,
            "initializer type mismatch: expected 'String', actual 'Int'.",
        ),
        error(
            "Bodies.kt",
            11,
            32,
            "initializer type mismatch: expected 'String', actual 'Int'.",
        ),
        error("Header.kt", 1, 5, "names _, __, ___, ... are reserved in Kotlin."),
    ];
    assert_eq!(
        errors(&result.reference_stderr),
        expected,
        "kotlinc's diagnostics"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, expected, "krusty's diagnostics");
    assert_ne!(result.krusty_code, 0, "krusty accepted the reserved name");
}
