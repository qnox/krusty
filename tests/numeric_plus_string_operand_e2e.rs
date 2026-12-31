//! `+` concatenates only through `String.plus(Any?)`, `String?.plus(Any?)` and `Char.plus(String)`.
//! A numeric receiver with a `String` operand has no applicable `plus`, and kotlinc rejects it.
//! The wording is the builtin-operator one; kotlinc's candidate list is the separate naming work.

use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn a_numeric_receiver_has_no_plus_for_a_string_operand() {
    let source = r#"fun f(n: Int, l: Long, d: Double, b: Byte, s: String) {
    val a = n + s
    val c = l + s
    val e = d + s
    val g = b + s
}
"#;
    let result = common::compiler_diagnostics_with_reference_args(&[("Main.kt", source)], &[], &[]);
    assert_ne!(result.reference_code, 0, "kotlinc rejects the program");
    // kotlinc's four errors, at the operand, before krusty's wording is pinned below.
    assert_eq!(
        errors(&result.reference_stderr)
            .iter()
            .map(|error| (
                error.line,
                error.column,
                error.message.lines().next().unwrap_or_default()
            ))
            .collect::<Vec<_>>(),
        [
            (2, 15, "none of the following candidates is applicable:"),
            (3, 15, "none of the following candidates is applicable:"),
            (4, 15, "none of the following candidates is applicable:"),
            (5, 15, "none of the following candidates is applicable:"),
        ]
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    assert_eq!(
        krusty
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (2, 13, "operator cannot be applied to 'Int' and 'String'"),
            (3, 13, "operator cannot be applied to 'Long' and 'String'"),
            (4, 13, "operator cannot be applied to 'Double' and 'String'"),
            (5, 13, "operator cannot be applied to 'Byte' and 'String'"),
        ]
    );
}

#[test]
fn string_receivers_and_char_plus_string_still_concatenate() {
    let source =
        include_str!("box_regressions/PlusConcatenatesOnlyThroughStringAndCharReceivers.kt");
    assert_eq!(common::expect_box_run_with_stdlib(source, "Main"), "OK");
}
