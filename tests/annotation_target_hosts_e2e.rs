//! An annotation applied to a declaration whose kind its `@Target` does not list is a
//! WRONG_ANNOTATION_TARGET error naming that declaration kind (kotlinc).

use super::common;
use super::diagnostics_parity_support::errors;

const SOURCE: &str = "@Target(AnnotationTarget.CONSTRUCTOR)
annotation class OnlyConstructor

@Target(AnnotationTarget.FUNCTION)
annotation class OnlyFunction

@Target(AnnotationTarget.CLASS)
annotation class OnlyClass

@OnlyConstructor
annotation class Derived

@OnlyConstructor
class Plain(@OnlyConstructor val x: Int) {
    @OnlyConstructor constructor() : this(0)
    @OnlyClass
    fun member() {}
}

@OnlyConstructor
enum class Colour @OnlyConstructor constructor() {
    @OnlyConstructor RED,
}

@OnlyFunction
interface Face

@OnlyFunction
object Single

@OnlyClass
fun top(@OnlyClass y: @OnlyClass Int): Int {
    @OnlyClass
    fun local(@OnlyClass z: Int) = z + 1
    @OnlyClass
    val inner = local(y)
    return inner
}

@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class OnlyExpression

fun statements(): Int {
    var v = 0
    @OnlyExpression v += 1
    @OnlyExpression v = 4
    return v
}
";

#[test]
fn an_annotation_on_a_declaration_its_targets_do_not_list_is_rejected_like_kotlinc() {
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("TargetHosts.kt", SOURCE)], std::slice::from_ref(&stdlib));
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
        [
            (10, 1, "this annotation is not applicable to target 'annotation class'. Applicable targets: constructor"),
            (13, 1, "this annotation is not applicable to target 'class'. Applicable targets: constructor"),
            (14, 13, "this annotation is not applicable to target 'value parameter'. Applicable targets: constructor"),
            (16, 5, "this annotation is not applicable to target 'member function'. Applicable targets: class"),
            (20, 1, "this annotation is not applicable to target 'enum class'. Applicable targets: constructor"),
            (22, 5, "this annotation is not applicable to target 'enum entry'. Applicable targets: constructor"),
            (25, 1, "this annotation is not applicable to target 'interface'. Applicable targets: function"),
            (28, 1, "this annotation is not applicable to target 'standalone object'. Applicable targets: function"),
            (31, 1, "this annotation is not applicable to target 'top level function'. Applicable targets: class"),
            (32, 9, "this annotation is not applicable to target 'value parameter'. Applicable targets: class"),
            (32, 23, "this annotation is not applicable to target 'type usage'. Applicable targets: class"),
            (33, 5, "this annotation is not applicable to target 'local function'. Applicable targets: class"),
            (34, 15, "this annotation is not applicable to target 'value parameter'. Applicable targets: class"),
            (35, 5, "this annotation is not applicable to target 'local variable'. Applicable targets: class"),
        ]
    );
}

#[test]
fn an_annotation_on_a_typealias_is_checked_like_kotlinc() {
    let source = "@Target(AnnotationTarget.CLASS)
annotation class OnlyClass

class Real

@OnlyClass
typealias Rejected = Real

@Unknown
typealias Missing = Real
";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("TypealiasTargets.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (6, 1, "this annotation is not applicable to target 'typealias'. Applicable targets: class"),
            (9, 2, "unresolved reference 'Unknown'."),
        ]
    );
}

#[test]
fn illegal_annotation_targets_keep_their_named_source_diagnostic() {
    let source = r#"@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class ParameterOnly(val number: Int)

@ParameterOnly(1)
class WrongHost

fun (@ParameterOnly(2) String).extension(): Int = length
"#;
    let args = ["-Xrender-internal-diagnostic-names".into()];
    common::assert_error_blocks_match_kotlinc(&[("TargetNames.kt", source)], &args);
}

#[test]
fn an_annotation_factory_call_is_not_an_annotation_constant() {
    let source = r#"package nested

annotation class Leaf(val n: Int)
@Retention(AnnotationRetention.SOURCE)
@Target(AnnotationTarget.EXPRESSION)
annotation class Envelope(val nested: Leaf)

fun check(factory: () -> Leaf) {
    @Envelope(Leaf(1)) 0
    fun Leaf() = nested.Leaf(2)
    @Envelope(Leaf()) 1
    @Envelope(factory()) 2
}
"#;
    let result =
        common::compiler_diagnostics(&[("NestedAnnotation.kt", source)], &[common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "nested annotation construction");
    let carets = |report: &str| {
        report
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && line.bytes().all(|byte| byte == b'^'))
            .map(str::len)
            .collect::<Vec<_>>()
    };
    assert_eq!(carets(&result.reference_stderr), [6, 9]);
    assert_eq!(carets(&result.krusty_stderr), [6, 9]);
}

#[test]
fn an_annotation_on_a_destructuring_entry_is_resolved_and_checked_like_kotlinc() {
    let source = r#"@Target(AnnotationTarget.CLASS)
annotation class OnlyClass
@Target(AnnotationTarget.LOCAL_VARIABLE)
annotation class Local(val n: Int)

fun declarations() {
    val (@Missing a, b) = 1 to 2
    val (@OnlyClass c, d) = 1 to 2
    val (@Local("x") e, g) = 1 to 2
    val (@Local(1) h, i) = 1 to 2
    for ((@Missing k, v) in mapOf(1 to 2)) { }
    listOf(1 to 2).forEach { (@OnlyClass x, y) -> }
}
"#;
    let result =
        common::compiler_diagnostics(&[("EntryAnnotations.kt", source)], &[common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "destructuring entry annotations");
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (7, 11, "unresolved reference 'Missing'."),
            (
                8,
                10,
                "this annotation is not applicable to target 'local variable'. Applicable targets: class"
            ),
            (
                9,
                17,
                "argument type mismatch: actual type is 'String', but 'Int' was expected."
            ),
            (11, 12, "unresolved reference 'Missing'."),
            (
                12,
                31,
                "this annotation is not applicable to target 'local variable'. Applicable targets: class"
            ),
        ]
    );
}
