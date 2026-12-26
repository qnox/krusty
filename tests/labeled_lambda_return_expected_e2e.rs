//! A `return@label` carries its lambda's expected result type.
//!
//! An inline lambda's TAIL expression is checked against the result type the call site expects, so
//! `run { … ; emptyList() }` infers `List<Long>` from the declared result. A labelled return out of
//! the same lambda was checked with no expectation at all, so `return@run emptyList()` inferred an
//! unconstrained element type. Merging that with the tail's `List<Long>` produced `Any`, and the
//! declaration was then rejected against its own declared type:
//! `type mismatch: inferred type is Any but List<Long> was expected`.
//!
//! Both exits of a lambda are the same result position and must be judged against the same
//! expectation.

use super::common;
use std::path::Path;

#[derive(Debug, Eq, PartialEq)]
struct ObservedError {
    file: String,
    line: usize,
    column: usize,
    message: String,
}

fn errors(output: &str) -> Vec<ObservedError> {
    output
        .lines()
        .filter_map(|rendered| {
            let (location, message) = rendered.split_once("error:")?;
            let location = location.trim().trim_end_matches(':');
            let mut fields = location.rsplitn(3, ':');
            let column = fields
                .next()
                .expect("error diagnostic must contain a column")
                .trim()
                .parse()
                .expect("error diagnostic column must be numeric");
            let line = fields
                .next()
                .expect("error diagnostic must contain a line")
                .trim()
                .parse()
                .expect("error diagnostic line must be numeric");
            let path = fields
                .next()
                .expect("error diagnostic must contain a file")
                .trim();
            Some(ObservedError {
                file: Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_string(),
                line,
                column,
                message: message.trim().to_string(),
            })
        })
        .collect()
}

/// A labelled return whose value genuinely does not fit the lambda's result is still rejected —
/// the expectation must inform inference, not paper over a mismatch. Both compilers' output is
/// asserted.
#[test]
fn a_labeled_return_of_the_wrong_type_is_still_rejected() {
    const MAIN: &str = "fun pick(empty: Boolean): List<Long> =\n\
\x20   run {\n\
\x20       if (empty) return@run \"not a list\"\n\
\x20       listOf(1L)\n\
\x20   }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", MAIN)], &[]);
    let expected = vec![ObservedError {
        file: "Main.kt".to_string(),
        line: 3,
        column: 31,
        message: "return type mismatch: expected 'List<Long>', actual 'String'.".to_string(),
    }];
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);

    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!(reference, expected, "complete ordered kotlinc diagnostics");
    assert_eq!(krusty, expected, "complete ordered krusty diagnostics");
}
