//! A label written before the annotations of a trailing lambda is no label of it: kotlinc reads
//! the identifier as an infix operation reference and the `@` after it as an annotation that names
//! nothing. Each program is judged against the reference compiler's complete error list.

use super::common;
use super::diagnostics_parity_support::errors;

fn assert_errors_match_kotlinc(file: &str, source: &str, expected: &[(usize, usize, &str)]) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(&[(file, source)], std::slice::from_ref(&stdlib));
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        expected
    );
}

const ANNOTATION_IDENTIFIER: &str = "syntax error: Expected annotation identifier after '@'.";

#[test]
fn a_label_before_the_annotations_of_a_trailing_lambda_is_rejected_like_kotlinc() {
    let source = "annotation class Fn\n\
                  fun nr(x: Int) = x\n\
                  fun t1() { nr(1) l@ @Fn { it } }\n";
    assert_errors_match_kotlinc(
        "LabelBeforeAnnotations.kt",
        source,
        &[
            (3, 18, "unresolved reference 'l' on receiver of type 'Int'."),
            (3, 19, ANNOTATION_IDENTIFIER),
            (3, 27, "unresolved reference 'it'."),
        ],
    );
}

#[test]
fn a_label_after_an_operand_is_an_infix_name_followed_by_a_bare_at_like_kotlinc() {
    let source = "infix fun Int.l(f: Int) = this\n\
                  fun t2() { 1 l@ 3 }\n";
    assert_errors_match_kotlinc(
        "InfixNameBeforeAt.kt",
        source,
        &[(2, 15, ANNOTATION_IDENTIFIER)],
    );
}
