//! The bodies of an object literal's members are checked once and report to the user like any
//! other body, whether or not the member declares its result type, against kotlinc's complete
//! error list.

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

#[test]
fn a_member_function_with_an_inferred_result_reports_its_body_diagnostics_like_kotlinc() {
    let source = "fun operand() {\n\
                  \x20   val o = object {\n\
                  \x20       fun inferred() = undefinedName\n\
                  \x20       fun declared(): Int = undefinedName\n\
                  \x20   }\n\
                  }\n";
    assert_errors_match_kotlinc(
        "ObjectLiteralMemberBodies.kt",
        source,
        &[
            (3, 26, "unresolved reference 'undefinedName'."),
            (4, 31, "unresolved reference 'undefinedName'."),
        ],
    );
}

#[test]
fn an_annotation_in_an_inferred_member_function_of_an_object_literal_is_checked_like_kotlinc() {
    let source = "@Target(AnnotationTarget.CLASS)\n\
                  annotation class ClassAnn\n\
                  fun owner() {\n\
                  \x20   val o = object {\n\
                  \x20       fun inferred() = @ClassAnn 8\n\
                  \x20       private fun hidden() = @ClassAnn 9\n\
                  \x20   }\n\
                  }\n";
    assert_errors_match_kotlinc(
        "ObjectLiteralMemberAnnotations.kt",
        source,
        &[
            (5, 26, "this annotation is not applicable to target 'expression'. Applicable targets: class"),
            (6, 32, "this annotation is not applicable to target 'expression'. Applicable targets: class"),
        ],
    );
}
