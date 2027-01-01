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

const SERIALIZABLE_ON_INLINED: &str =
    "'@JvmSerializableLambda' is not applicable to inlined function literals.";

#[test]
fn a_serializable_lambda_annotation_on_an_inlined_function_literal_is_rejected_like_kotlinc() {
    let source = "import kotlin.jvm.JvmSerializableLambda as J\n\
                  inline fun inlineArg(f: () -> Unit) = f()\n\
                  inline fun crossInlineArg(crossinline f: () -> Unit) = { f() }\n\
                  inline fun noInlineArg(noinline f: () -> Unit) = f\n\
                  fun test() {\n\
                  \x20   inlineArg(@J { })\n\
                  \x20   crossInlineArg(@J { })\n\
                  \x20   noInlineArg(@J { })\n\
                  \x20   inlineArg (@J fun () {})\n\
                  \x20   crossInlineArg (@J fun () {})\n\
                  \x20   noInlineArg (@J fun () {})\n\
                  }\n";
    assert_errors_match_kotlinc(
        "SerializableLambdaInlined.kt",
        source,
        &[
            (6, 15, SERIALIZABLE_ON_INLINED),
            (7, 20, SERIALIZABLE_ON_INLINED),
            (9, 16, SERIALIZABLE_ON_INLINED),
            (10, 21, SERIALIZABLE_ON_INLINED),
        ],
    );
}

#[test]
fn a_serializable_lambda_annotation_is_rejected_on_every_expression_that_is_no_lambda_like_kotlinc()
{
    let source = "import kotlin.jvm.JvmSerializableLambda as J\n\
                  fun foo() {}\n\
                  val top = @J 1\n\
                  class C {\n\
                  \x20   val member = @J 2\n\
                  \x20   fun method() = @J 3\n\
                  \x20   init { @J 4 }\n\
                  }\n\
                  fun body() {\n\
                  \x20   @J 1\n\
                  \x20   val local = @J 2\n\
                  \x20   val o = @J object {}\n\
                  \x20   val r = @J ::foo\n\
                  \x20   val ok = listOf(@J {})[0]\n\
                  \x20   val bad = listOf(@J 1)[0]\n\
                  }\n";
    let target = |host: &str| {
        format!(
            "this annotation is not applicable to target '{host}'. Applicable targets: lambda expression"
        )
    };
    let hosts = [
        (3, 11, "top level property with backing field"),
        (5, 18, "member property with backing field"),
        (6, 20, "member function"),
        (7, 12, "initializer"),
        (10, 5, "top level function"),
        (11, 17, "local variable"),
        (12, 13, "object literal"),
        (13, 13, "local variable"),
        (15, 22, "local variable"),
    ];
    let expected = hosts
        .iter()
        .map(|&(line, column, host)| (line, column, target(host)))
        .collect::<Vec<_>>();
    let borrowed = expected
        .iter()
        .map(|(line, column, message)| (*line, *column, message.as_str()))
        .collect::<Vec<_>>();
    assert_errors_match_kotlinc("SerializableLambdaTargets.kt", source, &borrowed);
}

#[test]
fn a_serializable_lambda_annotation_names_the_nearest_declaration_like_kotlinc() {
    let source = "import kotlin.jvm.JvmSerializableLambda as J\n\
                  val getterOwner: Int\n\
                  \x20   get() = @J 1\n\
                  var setterOwner: Int = 0\n\
                  \x20   set(value) { @J 2 }\n\
                  fun withDefault(p: Int = @J 3) = p\n\
                  class Secondary {\n\
                  \x20   constructor(x: Int) : this(x, @J 4)\n\
                  \x20   constructor(x: Int, y: Int)\n\
                  }\n\
                  fun outer() {\n\
                  \x20   fun inner() = @J 5\n\
                  \x20   val lazy by lazy { @J 6 }\n\
                  \x20   val o = object {\n\
                  \x20       val member = @J 7\n\
                  \x20       fun method() = @J 8\n\
                  \x20   }\n\
                  }\n";
    let target = |host: &str| {
        format!(
            "this annotation is not applicable to target '{host}'. Applicable targets: lambda expression"
        )
    };
    let hosts = [
        (3, 13, "getter"),
        (5, 18, "setter"),
        (6, 26, "value parameter"),
        (8, 35, "constructor"),
        (12, 19, "local function"),
        (15, 22, "member property with backing field"),
        (16, 24, "member function"),
    ];
    let expected = hosts
        .iter()
        .map(|&(line, column, host)| (line, column, target(host)))
        .collect::<Vec<_>>();
    let borrowed = expected
        .iter()
        .map(|(line, column, message)| (*line, *column, message.as_str()))
        .collect::<Vec<_>>();
    assert_errors_match_kotlinc("SerializableLambdaHosts.kt", source, &borrowed);
}

#[test]
fn suppressing_the_retention_diagnostic_does_not_hide_the_serializable_lambda_error() {
    let source = "@file:Suppress(\"NON_SOURCE_ANNOTATION_ON_INLINED_LAMBDA_EXPRESSION\")\n\
                  import kotlin.jvm.JvmSerializableLambda as J\n\
                  inline fun inlineArg(f: () -> Unit) = f()\n\
                  fun test() {\n\
                  \x20   inlineArg(@J { })\n\
                  }\n";
    assert_errors_match_kotlinc(
        "SerializableLambdaSuppressed.kt",
        source,
        &[(5, 15, SERIALIZABLE_ON_INLINED)],
    );
}
