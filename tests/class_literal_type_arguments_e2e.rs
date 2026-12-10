//! kotlinc's `FirClassLiteralChecker` for a class literal whose left-hand side is written with
//! type arguments that select nothing: a reified type parameter, or a typealias. The useless forms
//! keep a deprecation warning until `ForbidUselessTypeArgumentsIn25`; any other typealias is always
//! the error.

use super::common;
use super::diagnostics_parity_support::{
    forbid_useless_type_arguments, useless_type_arguments_deprecation,
};

const NOT_A_CLASS: &str = "only classes are allowed on the left-hand side of a class literal.";
const TYPE_PARAMETER: &str = "type arguments are not allowed for type parameters.";

/// Compile `sources` with both compilers, passing `args` to each, and require the same complete
/// errors and warnings, which must also be `errors` and `warnings`.
fn assert_matches_kotlinc(
    sources: &[(&str, &str)],
    args: &[&str],
    errors: &[String],
    warnings: &[String],
) {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result =
        common::compiler_diagnostics_with_shared_args(sources, &[common::stdlib_jar()], &args);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |diagnostics: &[common::CompilerError]| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let kotlinc_warnings = render(&common::compiler_warnings(&result.reference_stderr));
    assert_eq!(
        kotlinc_errors, errors,
        "kotlinc\n{}",
        result.reference_stderr
    );
    assert_eq!(
        kotlinc_warnings, warnings,
        "kotlinc\n{}",
        result.reference_stderr
    );
    assert_eq!(
        render(&common::compiler_errors(&krusty_output)),
        kotlinc_errors,
        "errors\n{krusty_output}"
    );
    assert_eq!(
        render(&common::compiler_warnings(&krusty_output)),
        kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

const LITERALS: &str = "\
typealias No2 = String
typealias Yes2<T> = No2
typealias No3 = Array<String>
typealias Yes3<T> = No3
typealias Str = String
typealias Arr<T> = Array<T>
typealias Lst<T> = List<T>

object OutObject {
    object InObject
}
typealias OutObjectInObject = OutObject.InObject
typealias OutObjectInObjectWithT<T> = OutObject.InObject

inline fun <reified T> reified() = T<Int>::class
inline fun <reified T> reified2() = T<Int, String>::class
inline fun <reified T> plain() = T::class

val a = Yes2<Int>::class
val b = Yes3<Int>::class
val c = Yes2<Int, String>::class
val d = Yes3<Int, String>::class
val e = Str<Int>::class
val f = OutObjectInObject<Any>::class
val g = OutObjectInObjectWithT<Any>::class
val h = Array<Int>::class
val i = Arr<Int>::class
val j = Arr<Int, Int>::class

@Suppress(\"WRONG_NUMBER_OF_TYPE_ARGUMENTS_IN_GET_CLASS_WARNING\")
val s = Str<Int>::class
";

/// Every diagnostic kotlinc reports on [`LITERALS`] without the `@Suppress`ed one, in order.
fn literal_diagnostics() -> Vec<(&'static str, String)> {
    vec![
        ("Literals.kt:15:37", TYPE_PARAMETER.to_string()),
        ("Literals.kt:16:38", TYPE_PARAMETER.to_string()),
        ("Literals.kt:19:9", NOT_A_CLASS.to_string()),
        ("Literals.kt:20:9", NOT_A_CLASS.to_string()),
        (
            "Literals.kt:21:13",
            "one type argument expected for 'typealias Yes2<T> = String'.".to_string(),
        ),
        (
            "Literals.kt:22:13",
            "one type argument expected for 'typealias Yes3<T> = Array<String>'.".to_string(),
        ),
        (
            "Literals.kt:23:12",
            "no type arguments expected for 'typealias Str = String'.".to_string(),
        ),
        (
            "Literals.kt:24:26",
            "no type arguments expected for 'typealias OutObjectInObject = OutObject.InObject'."
                .to_string(),
        ),
        ("Literals.kt:25:9", NOT_A_CLASS.to_string()),
        ("Literals.kt:27:9", NOT_A_CLASS.to_string()),
        (
            "Literals.kt:28:12",
            "one type argument expected for 'typealias Arr<T> = Array<T>'.".to_string(),
        ),
    ]
}

#[test]
fn useless_class_literal_type_arguments_are_deprecated() {
    let warnings = literal_diagnostics()
        .into_iter()
        .map(|(location, message)| {
            format!(
                "{location}: {message} {}",
                useless_type_arguments_deprecation()
            )
        })
        .collect::<Vec<_>>();
    assert_matches_kotlinc(&[("Literals.kt", LITERALS)], &[], &[], &warnings);
}

#[test]
fn forbidden_useless_class_literal_type_arguments_are_errors() {
    let mut errors = literal_diagnostics()
        .into_iter()
        .map(|(location, message)| format!("{location}: {message}"))
        .collect::<Vec<_>>();
    errors.push(
        "Literals.kt:31:12: no type arguments expected for 'typealias Str = String'.".to_string(),
    );
    assert_matches_kotlinc(
        &[("Literals.kt", LITERALS)],
        &[forbid_useless_type_arguments()],
        &errors,
        &[],
    );
}

const QUALIFIED_ALIASES: &str = "\
package aliases
typealias Str = String
typealias Boxed<T> = String
typealias Arr<T> = Array<T>
";

const QUALIFIED_LITERALS: &str = "\
val s = aliases.Str<Int>::class
val b = aliases.Boxed<Int>::class
val a = aliases.Arr<Int>::class
";

fn qualified_diagnostics(suffix: &str) -> Vec<String> {
    vec![
        format!(
            "Qualified.kt:1:20: no type arguments expected for 'typealias Str = String'.{suffix}"
        ),
        format!("Qualified.kt:2:9: {NOT_A_CLASS}{suffix}"),
        format!("Qualified.kt:3:9: {NOT_A_CLASS}{suffix}"),
    ]
}

/// A qualified path consumes the alias identity selected while walking that path. It must not
/// apply the alias first and fall into the generic class-literal diagnostic.
#[test]
fn qualified_alias_type_arguments_follow_the_class_literal_rule() {
    assert_matches_kotlinc(
        &[
            ("Aliases.kt", QUALIFIED_ALIASES),
            ("Qualified.kt", QUALIFIED_LITERALS),
        ],
        &[],
        &[],
        &qualified_diagnostics(&format!(" {}", useless_type_arguments_deprecation())),
    );
    assert_matches_kotlinc(
        &[
            ("Aliases.kt", QUALIFIED_ALIASES),
            ("Qualified.kt", QUALIFIED_LITERALS),
        ],
        &[forbid_useless_type_arguments()],
        &qualified_diagnostics(""),
        &[],
    );
}

/// The arguments remain diagnostically useless, but kotlinc still lets an exact-arity alias
/// application contribute to the inferred declaration signature: this publishes
/// `KClass<Array<Int>>`, not `KClass<Array<*>>`.
#[test]
fn an_inferred_useless_array_alias_literal_preserves_its_applied_type() {
    let source = "\
typealias Arr<T> = Array<T>
val literal = Arr<Int>::class
";
    assert_matches_kotlinc(
        &[("InferredUselessAliasClassLiteral.kt", source)],
        &[],
        &[],
        &[format!(
            "InferredUselessAliasClassLiteral.kt:2:15: {NOT_A_CLASS} {}",
            useless_type_arguments_deprecation()
        )],
    );
    common::assert_class_matches_kotlinc(
        "InferredUselessAliasClassLiteral",
        source,
        "InferredUselessAliasClassLiteralKt",
    );
}

/// An alias whose expansion has type arguments and is not an array, and a generic class itself,
/// never accepted type arguments on a class literal. The useless `Str<Int, Int>` beside them keeps
/// its warning, which kotlinc does not print beside an error.
#[test]
fn class_literal_of_a_generic_alias_with_type_arguments_is_an_error() {
    let source = "\
typealias Str = String
typealias Lst<T> = List<T>

val l = Lst<Int>::class
val m = List<Int>::class
val n = Str<Int, Int>::class
";
    assert_matches_kotlinc(
        &[("Generic.kt", source)],
        &[],
        &[
            format!("Generic.kt:4:9: {NOT_A_CLASS}"),
            format!("Generic.kt:5:9: {NOT_A_CLASS}"),
        ],
        &[],
    );
}

#[test]
fn non_reified_class_literals_name_the_selected_type_parameter() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "TypeParameterLiterals.kt",
        r#"import kotlin.reflect.KClass
annotation class Token(val value: KClass<*>)

class Generic<T> {
    @Token(T::class)
    fun invalid() = Unit

    fun bare() = T::class

    fun value(T: String): KClass<out String> = T::class
}

inline fun <reified T : Any> valid(): KClass<T> = T::class
inline fun <reified T : Any> value(T: String): KClass<out String> = T::class
"#,
    )]);
}
