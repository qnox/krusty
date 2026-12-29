//! Annotations written on a lambda expression, an anonymous function or another expression, judged
//! like kotlinc: the target an annotation class allows (WRONG_ANNOTATION_TARGET) and the one an
//! inlined lambda may carry (NON_SOURCE_ANNOTATION_ON_INLINED_LAMBDA_EXPRESSION), each against the
//! reference compiler's complete error list.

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

fn assert_accepted_like_kotlinc(file: &str, source: &str) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(&[(file, source)], std::slice::from_ref(&stdlib));
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty_errors, Vec::new(), "krusty rejected the source");
    assert_eq!(
        errors(&result.reference_stderr),
        Vec::new(),
        "kotlinc rejected the source"
    );
}

const INLINED: &str = "the lambda expression here is an inlined argument, so this annotation \
    cannot be stored anywhere.";

#[test]
fn a_retained_annotation_on_an_inlined_lambda_is_rejected_like_kotlinc() {
    let source = "@Target(AnnotationTarget.FUNCTION)\n\
                  annotation class FunAnn\n\
                  @Target(AnnotationTarget.FUNCTION)\n\
                  @Retention(AnnotationRetention.BINARY)\n\
                  annotation class BinaryAnn\n\
                  @Target(AnnotationTarget.FUNCTION)\n\
                  @Retention(AnnotationRetention.SOURCE)\n\
                  annotation class SourceAnn\n\
                  inline fun fast(arg: () -> Int) = arg()\n\
                  inline fun fast2(x: Int, arg: () -> Int) = x + arg()\n\
                  inline fun cross(crossinline arg: () -> Int) = { arg() }\n\
                  inline fun slow(noinline arg: () -> Int) = arg\n\
                  fun plain(arg: () -> Int) = arg()\n\
                  fun test(value: Int) {\n\
                  \x20   fast(@FunAnn { value })\n\
                  \x20   fast2(1, @FunAnn { value })\n\
                  \x20   fast(@BinaryAnn { value })\n\
                  \x20   cross(@FunAnn { value })\n\
                  \x20   fast(@SourceAnn { value })\n\
                  \x20   fast2(1, @SourceAnn { value })\n\
                  \x20   slow(@FunAnn { value })\n\
                  \x20   plain(@FunAnn { value })\n\
                  }\n";
    assert_errors_match_kotlinc(
        "InlinedLambdaAnnotations.kt",
        source,
        &[
            (15, 10, INLINED),
            (16, 14, INLINED),
            (17, 10, INLINED),
            (18, 11, INLINED),
        ],
    );
}

#[test]
fn an_annotation_that_allows_no_expression_is_rejected_on_an_expression_like_kotlinc() {
    let source = "@Target(AnnotationTarget.FUNCTION)\n\
                  annotation class FunAnn\n\
                  @Target(AnnotationTarget.CLASS)\n\
                  annotation class ClassAnn\n\
                  fun gav() = 13\n\
                  fun bar(arg: () -> Int) = arg()\n\
                  fun test(value: Int) {\n\
                  \x20   val f = fun(): Int { return 42 }\n\
                  \x20   bar(@FunAnn f)\n\
                  \x20   bar(@FunAnn ::gav)\n\
                  \x20   bar(@ClassAnn { value })\n\
                  \x20   bar(@ClassAnn fun(): Int = 1)\n\
                  \x20   val o = @FunAnn object {}\n\
                  }\n";
    assert_errors_match_kotlinc(
        "ExpressionAnnotationTargets.kt",
        source,
        &[
            (9, 9, "this annotation is not applicable to target 'expression'. Applicable targets: function"),
            (10, 9, "this annotation is not applicable to target 'expression'. Applicable targets: function"),
            (11, 9, "this annotation is not applicable to target 'anonymous function'. Applicable targets: class"),
            (12, 9, "this annotation is not applicable to target 'anonymous function'. Applicable targets: class"),
            (13, 13, "this annotation is not applicable to target 'object literal'. Applicable targets: function"),
        ],
    );
}

#[test]
fn an_annotation_that_allows_an_expression_or_a_function_is_accepted_on_lambdas() {
    let source = "@Target(AnnotationTarget.FUNCTION)\n\
                  annotation class FunAnn\n\
                  @Target(AnnotationTarget.EXPRESSION)\n\
                  @Retention(AnnotationRetention.SOURCE)\n\
                  annotation class ExprAnn\n\
                  @Target(AnnotationTarget.CLASS)\n\
                  annotation class ClassAnn\n\
                  fun bar(arg: () -> Int) = arg()\n\
                  inline fun fast(arg: () -> Int) = arg()\n\
                  inline fun keep(value: Any) = value\n\
                  inline fun maybe(noinline arg: (() -> Int)?) = arg\n\
                  fun test(value: Int) {\n\
                  \x20   keep(@FunAnn { value })\n\
                  \x20   maybe(@FunAnn { value })\n\
                  \x20   fast(@Suppress(\"NON_SOURCE_ANNOTATION_ON_INLINED_LAMBDA_EXPRESSION\") @FunAnn { value })\n\
                  \x20   bar(@FunAnn { value })\n\
                  \x20   bar(@ExprAnn { value })\n\
                  \x20   val f = @FunAnn fun(): Int { return 42 }\n\
                                    \x20   bar(f)\n\
                  \x20   val o = @ClassAnn object {}\n\
                  }\n";
    assert_accepted_like_kotlinc("LambdaAnnotationTargets.kt", source);
}
