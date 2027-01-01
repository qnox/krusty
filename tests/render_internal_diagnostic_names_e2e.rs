//! `-Xrender-internal-diagnostic-names`: kotlinc prints each named diagnostic as `[NAME] message`,
//! keeping the message's own capital, and leaves an unnamed one as it renders without the flag.

use std::fs;
use std::process::Command;

use krusty::features::LangFeatures;
use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

const SOURCE: &str = "fun f() = 1\n";

/// Remove only kotlinc's source excerpts, which krusty's plain renderer does not print. What remains
/// is the complete ordered diagnostic ledger.
fn diagnostic_ledger(stderr: &[u8]) -> Vec<String> {
    source_ledger(stderr, SOURCE)
}

/// [`diagnostic_ledger`] for a compilation of `source`.
fn source_ledger(stderr: &[u8], source: &str) -> Vec<String> {
    std::str::from_utf8(stderr)
        .expect("compiler diagnostics are UTF-8")
        .lines()
        .filter(|line| {
            !source.lines().any(|source_line| source_line == *line)
                && !line.chars().all(|c| c == ' ' || c == '^')
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn named_diagnostics_render_their_names_like_kotlinc() {
    struct Case {
        tag: &'static str,
        arguments: &'static [&'static str],
        code: i32,
        diagnostics: Vec<String>,
    }

    let krusty = common::krusty_binary();
    let dir = std::env::temp_dir().join(format!(
        "krusty_render_diagnostic_names_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // Recorded kotlinc diagnostics retain the source path, so keep it stable across processes.
    let source = std::path::Path::new("target/test-sources/render-internal-diagnostic-names/F.kt");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(source, SOURCE).expect("write source");
    let location = source.display();
    let named_visibility = format!(
        "{location}:1:1: warning: [NO_EXPLICIT_VISIBILITY_IN_API_MODE_WARNING] Visibility must be specified in explicit API mode."
    );
    let named_return = format!(
        "{location}:1:5: warning: [NO_EXPLICIT_RETURN_TYPE_IN_API_MODE_WARNING] Return type must be specified in explicit API mode."
    );
    let language_version = LangFeatures::from_environment().language_version();
    let cases = vec![
        Case {
            tag: "names-hidden-by-default",
            arguments: &["-Xexplicit-api=warning"],
            code: 0,
            diagnostics: vec![
                format!("{location}:1:1: warning: visibility must be specified in explicit API mode."),
                format!("{location}:1:5: warning: return type must be specified in explicit API mode."),
            ],
        },
        Case {
            tag: "named-source-warnings",
            arguments: &["-Xexplicit-api=warning", "-Xrender-internal-diagnostic-names"],
            code: 0,
            diagnostics: vec![named_visibility.clone(), named_return.clone()],
        },
        Case {
            tag: "named-source-errors",
            arguments: &["-Xexplicit-api=strict", "-Xrender-internal-diagnostic-names"],
            code: 1,
            diagnostics: vec![
                format!("{location}:1:1: error: [NO_EXPLICIT_VISIBILITY_IN_API_MODE] Visibility must be specified in explicit API mode."),
                format!("{location}:1:5: error: [NO_EXPLICIT_RETURN_TYPE_IN_API_MODE] Return type must be specified in explicit API mode."),
            ],
        },
        Case {
            tag: "named-module-warning",
            arguments: &[
                "-Xexplicit-api=warning",
                "-opt-in=does.not.Exist",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 0,
            diagnostics: vec![
                "warning: [OPT_IN_REQUIREMENT_MARKER_IS_UNRESOLVED] Opt-in requirement marker 'does.not.Exist' is unresolved. Make sure it's present in the module dependencies.".to_string(),
                named_visibility.clone(),
                named_return.clone(),
            ],
        },
        Case {
            tag: "named-command-line-warning",
            arguments: &[
                "-Xexplicit-api=warning",
                "-Xcontext-parameters",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 0,
            diagnostics: vec![
                format!("warning: [REDUNDANT_CLI_ARG] The argument '-Xcontext-parameters' is redundant for the current language version {language_version}."),
                named_visibility.clone(),
                named_return.clone(),
            ],
        },
        Case {
            tag: "werror-summary-stays-unnamed",
            arguments: &[
                "-Xexplicit-api=warning",
                "-Werror",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 1,
            diagnostics: vec![
                "error: warnings found and -Werror specified".to_string(),
                named_visibility.clone(),
                named_return.clone(),
            ],
        },
        Case {
            tag: "named-level-disables-a-source-warning",
            arguments: &[
                "-Xexplicit-api=warning",
                "-Xwarning-level=NO_EXPLICIT_VISIBILITY_IN_API_MODE_WARNING:disabled",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 0,
            diagnostics: vec![named_return],
        },
        Case {
            tag: "named-level-promotes-the-module-warning",
            arguments: &[
                "-Xexplicit-api=warning",
                "-opt-in=does.not.Exist",
                "-Xwarning-level=OPT_IN_REQUIREMENT_MARKER_IS_UNRESOLVED:error",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 1,
            diagnostics: vec![
                "error: [OPT_IN_REQUIREMENT_MARKER_IS_UNRESOLVED] Opt-in requirement marker 'does.not.Exist' is unresolved. Make sure it's present in the module dependencies.".to_string(),
            ],
        },
        Case {
            tag: "no-level-reaches-the-pre-release-warning",
            arguments: &[
                "-XXLanguage:+FullValueClasses",
                "-Xwarning-level=COMPILER_ARGUMENTS_WARNING:disabled",
                "-Xrender-internal-diagnostic-names",
            ],
            code: 0,
            diagnostics: [
                "warning: ATTENTION!",
                "This build uses unsafe internal compiler arguments:",
                "-XXLanguage:+FullValueClasses",
                "This mode is not recommended for production use,",
                "as no stability/compatibility guarantees are given on",
                "compiler or generated code. Use it at your own risk!",
                "warning: [COMPILER_ARGUMENTS_WARNING] Following manually enabled features will force generation of pre-release binaries: FullValueClasses",
            ]
            .map(str::to_string)
            .to_vec(),
        },
    ];

    for case in cases {
        let reference_out = dir.join(format!("{}-reference", case.tag));
        let mut reference_args = case
            .arguments
            .iter()
            .map(|argument| (*argument).to_string())
            .collect::<Vec<_>>();
        reference_args.extend([
            "-no-reflect".to_string(),
            "-d".to_string(),
            reference_out.display().to_string(),
            source.display().to_string(),
        ]);
        let (reference_code, reference_stderr) =
            common::byte_dump::with_recorded_diagnostics(|| {
                common::kotlinc_compile(&reference_args).expect("reference compiler unavailable")
            });
        assert_eq!(reference_code, case.code, "{}", case.tag);
        assert_eq!(
            diagnostic_ledger(reference_stderr.as_bytes()),
            case.diagnostics,
            "{}: reference diagnostics",
            case.tag
        );

        let krusty_out = dir.join(format!("{}-krusty", case.tag));
        let result = Command::new(&krusty)
            .args(case.arguments)
            .args(["-no-reflect", "-d"])
            .arg(&krusty_out)
            .arg(source)
            .output()
            .expect("run krusty");
        assert_eq!(result.status.code(), Some(case.code), "{}", case.tag);
        assert_eq!(
            diagnostic_ledger(&result.stderr),
            case.diagnostics,
            "{}: krusty diagnostics",
            case.tag
        );
        let stdout = if case.code == 0 {
            format!("ok: emitted 1 class file(s) to {}\n", krusty_out.display())
        } else {
            String::new()
        };
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            stdout,
            "{}",
            case.tag
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Errors keep kotlinc's names: the deprecation-cycle errors once their language feature forbids
/// the construct, and the reified, class-literal, qualifier and value-class errors.
#[test]
fn named_errors_render_their_names_like_kotlinc() {
    struct Case<'a> {
        file: &'static str,
        source: &'static str,
        arguments: &'a [&'static str],
        diagnostics: &'a [&'a str],
    }

    let mut unsafe_call = expected_unsafe_call("String?");
    unsafe_call[..1].make_ascii_uppercase();
    let receiver_suffix =
        super::diagnostics_parity_support::expected_wrong_receiver_suffix("String");
    let features = LangFeatures::from_environment();
    let kotlin_2_5 = features.reference().at_least(KotlinVersion::V2_5_0);
    let full_value_classes_flag = if kotlin_2_5 {
        "-Xfull-value-classes"
    } else {
        "-XXLanguage:+FullValueClasses"
    };
    let full_value_classes = format!(
        "Unsupported.kt:5:1: error: [UNSUPPORTED_FEATURE] The feature \"full value classes\" is experimental and should be enabled explicitly. This can be done by supplying the compiler argument '{full_value_classes_flag}', but note that no stability guarantees are provided."
    );
    let mut unsupported = Vec::new();
    if features.language_version() < LanguageVersion::V2_5 {
        unsupported.push("Unsupported.kt:2:9: error: [UNSUPPORTED_FEATURE] The feature \"name based destructuring\" is only available since language version 2.5");
    }
    unsupported.push(&full_value_classes);
    let (deprecated, replacement) = if kotlin_2_5 {
        ("2.2", "2.3")
    } else {
        ("2.1", "2.2")
    };
    let deprecation = format!(
        "warning: [DEPRECATED_LANGUAGE_VERSION] Language version {deprecated} is deprecated and its support will be removed in a future version of Kotlin. Update the version to {replacement}."
    );
    let mut forbidden = Vec::new();
    if !kotlin_2_5 {
        forbidden.extend([
            "warning: [EXPERIMENTAL_LANGUAGE_VERSION] Language version 2.5 is experimental, there are no backwards compatibility guarantees for new language and library features. Use the stable version 2.4 instead.",
            "Forbidden.kt:3:12: error: [CLASS_LITERAL_LHS_NOT_A_CLASS] Only classes are allowed on the left-hand side of a class literal.",
            "Forbidden.kt:4:15: error: [WRONG_NUMBER_OF_TYPE_ARGUMENTS] One type argument expected for 'typealias Two<T> = String'.",
            "Forbidden.kt:5:32: error: [TYPE_ARGUMENTS_NOT_ALLOWED] Type arguments are not allowed for type parameters.",
            "Forbidden.kt:6:28: error: [TYPE_ARGUMENTS_NOT_ALLOWED] Type arguments are not allowed when static member is accessed.",
        ]);
    }
    forbidden.push("Forbidden.kt:7:11: error: [PARENTHESIZED_PACKAGE_QUALIFIER_ERROR] Wrapping package qualifiers in parentheses is not allowed.");
    let cases = [
        Case {
            file: "Errors.kt",
            source: "\
typealias L<T> = List<T>
fun l() = L<Int>::class
@JvmInline value class V1(var x: Int)
@JvmInline value class V2(val x: Nothing)
@JvmInline value class V3(val x: V3)
object O
fun o() = O<Int>
inline fun <reified T> r(): String = T::class.java.name
fun <T> f1() = r<T>()
fun <T> f2() = r<Array<T>>()
fun f3() = r<Nothing>()
fun <T> f4() = r<T & Any>()
interface I1
interface I2
class C12 : I1, I2
class D12 : I1, I2
inline fun <reified T> ra(x: T): T = x
fun f5(b: Boolean) = ra(if (b) C12() else D12())
",
            arguments: &[],
            diagnostics: &[
                "Errors.kt:2:11: error: [CLASS_LITERAL_LHS_NOT_A_CLASS] Only classes are allowed on the left-hand side of a class literal.",
                "Errors.kt:3:27: error: [VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER] Value class primary constructor must only have final read-only ('val') property parameters.",
                "Errors.kt:4:34: error: [VALUE_CLASS_HAS_INAPPLICABLE_PARAMETER_TYPE] Value class cannot have value parameter of type 'kotlin/Nothing'.",
                "Errors.kt:5:34: error: [VALUE_CLASS_CANNOT_BE_RECURSIVE] Value class cannot be recursive.",
                "Errors.kt:7:12: error: [EXPLICIT_TYPE_ARGUMENTS_IN_PROPERTY_ACCESS] Object access cannot have explicit type arguments.",
                "Errors.kt:9:18: error: [TYPE_PARAMETER_AS_REIFIED] Cannot use 'T' as reified type parameter. Use a class instead.",
                "Errors.kt:10:18: error: [TYPE_PARAMETER_AS_REIFIED_ARRAY_ERROR] Cannot use 'T' as reified type parameter, since the array type parameter is not reified.",
                "Errors.kt:11:14: error: [REIFIED_TYPE_FORBIDDEN_SUBSTITUTION] Cannot use 'Nothing' as reified type parameter.",
                "Errors.kt:12:18: error: [DEFINITELY_NON_NULLABLE_AS_REIFIED] Cannot use definitely-non-nullable type as a reified type argument.",
                "Errors.kt:18:22: error: [TYPE_INTERSECTION_AS_REIFIED_ERROR] Type argument for reified type parameter 'T' was inferred to the intersection of ['I1' & 'I2']. Reification of an intersection type results in the common supertype being used. This may lead to subtle issues and an explicit type argument is encouraged.",
            ],
        },
        // Every position krusty reports an unresolved name from: an import, an annotation, a
        // supertype, a declared type, a read, a call, a member read, call and write, a callable
        // reference and an operator convention.
        Case {
            file: "Unresolved.kt",
            source: "\
import missing.Thing

@Absent
class C : Base()

class Box { var v = 1 }

fun f(b: Box, s: String, n: Number?): Missing {
    val a = unknown
    nothing()
    b.absent
    b.absent()
    b.gone = 2
    val r = ::lost
    var m = s
    m++
    return a
}
",
            arguments: &[],
            diagnostics: &[
                "Unresolved.kt:1:8: error: [UNRESOLVED_IMPORT] Unresolved reference 'missing'.",
                "Unresolved.kt:3:2: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Absent'.",
                "Unresolved.kt:4:11: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Base'.",
                "Unresolved.kt:8:39: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Missing'.",
                "Unresolved.kt:9:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'unknown'.",
                "Unresolved.kt:10:5: error: [UNRESOLVED_REFERENCE] Unresolved reference 'nothing'.",
                "Unresolved.kt:11:7: error: [UNRESOLVED_REFERENCE] Unresolved reference 'absent' on receiver of type 'Box'.",
                "Unresolved.kt:12:7: error: [UNRESOLVED_REFERENCE] Unresolved reference 'absent' on receiver of type 'Box'.",
                "Unresolved.kt:13:7: error: [UNRESOLVED_REFERENCE] Unresolved reference 'gone' on receiver of type 'Box'.",
                "Unresolved.kt:14:15: error: [UNRESOLVED_REFERENCE] Unresolved reference 'lost'.",
                "Unresolved.kt:16:6: error: [UNRESOLVED_REFERENCE] Unresolved reference 'inc' for operator '++' on receiver of type 'String'.",
            ],
        },
        // Every expected-type position krusty checks an expression against.
        Case {
            file: "Mismatch.kt",
            source: "\
fun take(i: Int) {}
fun r(): Int = \"s\"
fun g(): Int { return \"s\" }
val p: Int = \"s\"
var q = 1
fun f() {
    q = \"s\"
    take(\"s\")
    if (\"s\") {}
    take(null)
}
",
            arguments: &[],
            diagnostics: &[
                "Mismatch.kt:2:16: error: [RETURN_TYPE_MISMATCH] Return type mismatch: expected 'Int', actual 'String'.",
                "Mismatch.kt:3:23: error: [RETURN_TYPE_MISMATCH] Return type mismatch: expected 'Int', actual 'String'.",
                "Mismatch.kt:4:12: error: [INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'Int', actual 'String'.",
                "Mismatch.kt:7:7: error: [ASSIGNMENT_TYPE_MISMATCH] Assignment type mismatch: actual type is 'String', but 'Int' was expected.",
                "Mismatch.kt:8:10: error: [ARGUMENT_TYPE_MISMATCH] Argument type mismatch: actual type is 'String', but 'Int' was expected.",
                "Mismatch.kt:9:9: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
                "Mismatch.kt:10:10: error: [NULL_FOR_NONNULL_TYPE] Null cannot be a value of a non-null type 'Int'.",
            ],
        },
        // Every value-argument form kotlinc reports as an argument, and the do-while condition.
        Case {
            file: "ArgumentPositions.kt",
            source: "\
annotation class Ann(val x: Int)
@Ann(\"s\") fun ann() {}
fun <T : Number> one(t: T) {}
fun f() {
    one<Int>(\"s\")
    do {} while (\"s\")
}
",
            arguments: &[],
            diagnostics: &[
                "ArgumentPositions.kt:2:6: error: [ARGUMENT_TYPE_MISMATCH] Argument type mismatch: actual type is 'String', but 'Int' was expected.",
                "ArgumentPositions.kt:5:14: error: [ARGUMENT_TYPE_MISMATCH] Argument type mismatch: actual type is 'String', but 'Int' was expected.",
                "ArgumentPositions.kt:6:18: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
            ],
        },
        // The other positions krusty names, each pinned by kotlinc's report: delegation, getter,
        // local and lambda bodies, local and default-value initializers, every condition form and
        // the null literal in each family.
        Case {
            file: "MismatchPositions.kt",
            source: "\
interface I
class D(val s: String) : I by s
val get: Int get() = \"s\"
val nul: Int get() = null
var q = 1
fun f(b: Boolean, a: Any) {
    val v: Int = \"s\"
    val w: Int = null
    q = null
    if (\"s\" && b) {}
    while (\"s\") {}
    when { \"s\" -> {} }
    if (null) {}
    val l: () -> Int = { \"s\" }
    when (a) { is String if \"s\" -> {} else -> {} }
    fun loc(): Int = \"s\"
    fun def(p: Int = \"s\") {}
}
",
            arguments: &[],
            diagnostics: &[
                "MismatchPositions.kt:2:31: error: [TYPE_MISMATCH] Type mismatch: inferred type is 'String', but 'I' was expected.",
                "MismatchPositions.kt:3:22: error: [RETURN_TYPE_MISMATCH] Return type mismatch: expected 'Int', actual 'String'.",
                "MismatchPositions.kt:4:22: error: [NULL_FOR_NONNULL_TYPE] Null cannot be a value of a non-null type 'Int'.",
                "MismatchPositions.kt:7:16: error: [INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'Int', actual 'String'.",
                "MismatchPositions.kt:8:18: error: [NULL_FOR_NONNULL_TYPE] Null cannot be a value of a non-null type 'Int'.",
                "MismatchPositions.kt:9:9: error: [NULL_FOR_NONNULL_TYPE] Null cannot be a value of a non-null type 'Int'.",
                "MismatchPositions.kt:10:9: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
                "MismatchPositions.kt:11:12: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
                "MismatchPositions.kt:12:12: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
                "MismatchPositions.kt:13:9: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'Nothing?' but 'Boolean' was expected.",
                "MismatchPositions.kt:14:26: error: [RETURN_TYPE_MISMATCH] Return type mismatch: expected 'Int', actual 'String'.",
                "MismatchPositions.kt:15:29: error: [CONDITION_TYPE_MISMATCH] Condition type mismatch: inferred type is 'String' but 'Boolean' was expected.",
                "MismatchPositions.kt:16:22: error: [RETURN_TYPE_MISMATCH] Return type mismatch: expected 'Int', actual 'String'.",
                "MismatchPositions.kt:17:20: error: [INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'Int', actual 'String'.",
            ],
        },
        // A construct whose language feature the compilation does not enable: one a later
        // language version enables, and an experimental one.
        Case {
            file: "Unsupported.kt",
            source: "\
fun f(): Int {
    val [a, b] = listOf(1, 2)
    return a + b
}
value class V(val a: Int, val b: Int)
",
            arguments: &[],
            diagnostics: &unsupported,
        },
        // A context-parameter clause under a language version before the feature's.
        Case {
            file: "ContextOff.kt",
            source: "\
context(a: String)
fun f(): String = a
",
            arguments: &["-language-version", deprecated],
            diagnostics: &[
                &deprecation,
                "ContextOff.kt:1:1: error: [UNSUPPORTED_FEATURE] The feature \"context parameters\" is only available since language version 2.4",
            ],
        },
        // Checker errors that kotlinc reports under their own names.
        Case {
            file: "ClassifierWithoutValue.kt",
            source: r#"open class Parent
interface Marker
class Child : Parent(), Marker
interface ChildInterface : Marker
enum class Choice { One }

fun probe() {
    Child
    ChildInterface
    Choice
}
"#,
            arguments: &[],
            diagnostics: &[
                "ClassifierWithoutValue.kt:8:5: error: [NO_COMPANION_OBJECT] Classifier 'class Child : Parent, Marker' does not have a companion object, so it cannot be used as an expression.",
                "ClassifierWithoutValue.kt:9:5: error: [NO_COMPANION_OBJECT] Classifier 'interface ChildInterface : Marker' does not have a companion object, so it cannot be used as an expression.",
                "ClassifierWithoutValue.kt:10:5: error: [NO_COMPANION_OBJECT] Classifier 'enum class Choice : Enum<Choice>' does not have a companion object, so it cannot be used as an expression.",
            ],
        },
        Case {
            file: "Checks.kt",
            source: "\
annotation class A(val x: Int)
var n = 1
@A(n) fun a() {}
fun b(s: String?) = s.length
inline fun c(f: () -> Unit) { val g = f; g() }
class In<in T>(val t: T)
fun d() { val v = 1; v = 2 }
fun e(s: String?) = s.trim()
",
            arguments: &[],
            diagnostics: &[
                "Checks.kt:3:4: error: [ANNOTATION_ARGUMENT_MUST_BE_CONST] Annotation argument must be a compile-time constant.",
                &format!("Checks.kt:4:22: error: [UNSAFE_CALL] {unsafe_call}"),
                "Checks.kt:5:39: error: [USAGE_IS_NOT_INLINABLE] Illegal usage of inline parameter 'f: () -> Unit'. Add 'noinline' modifier to the parameter declaration.",
                "Checks.kt:6:23: error: [TYPE_VARIANCE_CONFLICT_ERROR] Type parameter 'T' is declared as 'in' but occurs in 'out' position in type 'T (of class In<in T>)'.",
                "Checks.kt:7:22: error: [VAL_REASSIGNMENT] 'val' cannot be reassigned.",
                &format!("Checks.kt:8:22: error: [UNSAFE_CALL] {unsafe_call}"),
            ],
        },
        // Definite-assignment errors of deferred locals.
        Case {
            file: "Flow.kt",
            source: "\
fun a(): Int { val x: Int; return x }
fun b() { val x: Int; val f = { x = 1 }; f() }
fun c(f: Boolean) { val x: Int; if (f) x = 1; x = 2 }
",
            arguments: &[],
            diagnostics: &[
                "Flow.kt:1:35: error: [UNINITIALIZED_VARIABLE] Variable 'x' must be initialized.",
                "Flow.kt:2:33: error: [CAPTURED_VAL_INITIALIZATION] Captured values cannot be initialized because of possible reassignments.",
                "Flow.kt:3:47: error: [VAL_REASSIGNMENT] 'val' cannot be reassigned.",
            ],
        },
        // A call whose type parameter inference leaves without a type.
        Case {
            file: "Infer.kt",
            source: "\
fun <T> make(): List<T> = emptyList()
fun use() { make() }
",
            arguments: &[],
            diagnostics: &[
                "Infer.kt:2:13: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
            ],
        },
        Case {
            file: "FixedResult.kt",
            source: r#"fun <T> fixed(block: () -> Unit): String = "value"
fun <T> distinct(block: () -> Unit): Double = 1.0
fun keep(value: String) = value
fun probe() {
    fixed { }
    val local = fixed { }
    val typed: String = fixed { }
    keep(fixed { })
    fixed<String> { }
    val branch = if (true) fixed { } else ""
    val bounded = distinct { }
}
fun <T> declaration() = fixed<T> { }
"#,
            arguments: &[],
            diagnostics: &[
                "FixedResult.kt:5:5: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "FixedResult.kt:6:17: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "FixedResult.kt:7:25: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "FixedResult.kt:8:10: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "FixedResult.kt:10:28: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "FixedResult.kt:11:19: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
            ],
        },
        Case {
            file: "OrderedOpenFormals.kt",
            source: r#"fun <T, U> produce(): T = TODO()

fun probe(flag: Boolean) {
    val result = produce()
    val branch = if (flag) produce() else produce()
}
"#,
            arguments: &[],
            diagnostics: &[
                "OrderedOpenFormals.kt:4:18: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "OrderedOpenFormals.kt:4:18: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'U'. Specify it explicitly.",
                "OrderedOpenFormals.kt:5:28: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "OrderedOpenFormals.kt:5:28: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'U'. Specify it explicitly.",
                "OrderedOpenFormals.kt:5:43: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'T'. Specify it explicitly.",
                "OrderedOpenFormals.kt:5:43: error: [CANNOT_INFER_PARAMETER_TYPE] Cannot infer type for type parameter 'U'. Specify it explicitly.",
            ],
        },
        // Equally specific top-level, member and `invoke` candidates, listed in declaration order.
        Case {
            file: "Amb.kt",
            source: "\
fun tie(a: Long): String = \"\"
fun tie(a: Byte): String = \"\"
class C { fun m(a: Long) {}; fun m(a: Byte) {}; operator fun invoke(a: Long) {}; operator fun invoke(a: Byte) {} }
fun use(c: C) { tie(1); c.m(1); c(1) }
",
            arguments: &[],
            diagnostics: &[
                "Amb.kt:4:17: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "fun tie(a: Long): String",
                "fun tie(a: Byte): String",
                "Amb.kt:4:27: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "fun m(a: Long): Unit",
                "fun m(a: Byte): Unit",
                "Amb.kt:4:33: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "fun invoke(a: Long): Unit",
                "fun invoke(a: Byte): Unit",
            ],
        },
        Case {
            file: "Equality.kt",
            source: r#"enum class A { ONE }
enum class B { ONE }
@JvmInline value class V(val value: Int)
@JvmInline value class W(val value: Int)
fun compareEnums(a: A, b: B): Boolean = a == b
fun compareValues(a: V, b: W): Boolean = a != b
fun compareEnumToInt(a: A): Boolean = a == 1
fun compareIntToValue(v: V): Boolean = 1 != v
fun compareNarrowedEnumToInt(a: A?): Boolean = a != null && a == 1
fun compareSmartCast(a: Any): Boolean = a is A && a == 1
fun compareExplicitEnumCast(a: Any): Boolean = (a as A) == 1
fun compareExplicitIntCast(n: Any?): Boolean = (n as Int) == 8
"#,
            arguments: &[],
            diagnostics: &[
                "Equality.kt:5:41: error: [INCOMPATIBLE_ENUM_COMPARISON_ERROR] Comparison of incompatible enums 'A' and 'B' is always unsuccessful.",
                "Equality.kt:6:42: error: [EQUALITY_NOT_APPLICABLE] Operator '!=' cannot be applied to 'V' and 'W'.",
                "Equality.kt:7:39: error: [EQUALITY_NOT_APPLICABLE] Operator '==' cannot be applied to 'A' and 'Int'.",
                "Equality.kt:8:40: error: [EQUALITY_NOT_APPLICABLE] Operator '!=' cannot be applied to 'Int' and 'V'.",
                "Equality.kt:9:61: error: [EQUALITY_NOT_APPLICABLE] Operator '==' cannot be applied to 'A' and 'Int'.",
                "Equality.kt:11:48: error: [EQUALITY_NOT_APPLICABLE] Operator '==' cannot be applied to 'A' and 'Int'.",
            ],
        },
        // Declarations sharing one identity: each lists the others with their resolved results.
        Case {
            file: "Conflicts.kt",
            source: "\
fun f(a: Int) {}
fun f(a: Int) {}
class D { fun m(a: Int): Int = 1; fun m(a: Int) {}; fun m(a: Int): String = \"\" }
",
            arguments: &[],
            diagnostics: &[
                "Conflicts.kt:1:1: error: [CONFLICTING_OVERLOADS] Conflicting overloads:",
                "fun f(a: Int): Unit",
                "Conflicts.kt:2:1: error: [CONFLICTING_OVERLOADS] Conflicting overloads:",
                "fun f(a: Int): Unit",
                "Conflicts.kt:3:11: error: [CONFLICTING_OVERLOADS] Conflicting overloads:",
                "fun m(a: Int): Unit",
                "fun m(a: Int): String",
                "Conflicts.kt:3:35: error: [CONFLICTING_OVERLOADS] Conflicting overloads:",
                "fun m(a: Int): Int",
                "fun m(a: Int): String",
                "Conflicts.kt:3:53: error: [CONFLICTING_OVERLOADS] Conflicting overloads:",
                "fun m(a: Int): Int",
                "fun m(a: Int): Unit",
            ],
        },
        // Type arguments outside their bounds: an alias's own expansion has a name of its own,
        // a classifier nested inside it does not. A call rejected by them names its candidate,
        // and so does a call rejected by its receiver alone.
        Case {
            file: "Bounds.kt",
            source: "\
class Box<T : Number>(val t: T)
typealias B<X> = Box<X>
typealias L<X> = List<Box<X>>
fun direct(): Box<String>? = null
fun expanded(): B<String>? = null
fun nested(): L<String>? = null
fun <T : Number> f(t: T) = t
fun call() = f<String>(\"\")
fun Int.ext() = 1
fun receiver(): Int { return \"\".ext() }
",
            arguments: &[],
            diagnostics: &[
                "Bounds.kt:4:19: error: [UPPER_BOUND_VIOLATED] Type argument is not within its bounds: type parameter 'T (of class Box<T : Number>)' must be subtype of 'Number', but actual: 'String'.",
                "Bounds.kt:5:19: error: [UPPER_BOUND_VIOLATED_IN_TYPEALIAS_EXPANSION] Type argument is not within its bounds: type parameter 'T (of class Box<T : Number>)' must be subtype of 'Number', but actual: 'String'.",
                "Bounds.kt:6:17: error: [UPPER_BOUND_VIOLATED] Type argument is not within its bounds: type parameter 'T (of class Box<T : Number>)' must be subtype of 'Number', but actual: 'String'.",
                "Bounds.kt:8:14: error: [INAPPLICABLE_CANDIDATE] Inapplicable candidate(s): fun <T : Number> f(t: T): T",
                "Bounds.kt:8:16: error: [UPPER_BOUND_VIOLATED] Type argument is not within its bounds: type parameter 'T (of fun <T : Number> f)' must be subtype of 'Number', but actual: 'String'.",
                &format!("Bounds.kt:10:33: error: [UNRESOLVED_REFERENCE_WRONG_RECEIVER] Candidate 'fun Int.ext(): Int' is inapplicable because of a receiver type mismatch.{receiver_suffix}"),
            ],
        },
        // A parameter without a default that the call leaves unpassed: source, constructor,
        // annotation and library callees all report it at the callee's name.
        Case {
            file: "Missing.kt",
            source: "\
fun two(a: Int, b: Int) = a + b
class P(val x: Int, val y: Int)
annotation class Tag(val value: String)
@Tag fun tagged() {}
fun use() { two(1); P(y = 2); listOf(1).subList(0) }
",
            arguments: &[],
            diagnostics: &[
                "Missing.kt:4:2: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'value'.",
                "Missing.kt:5:13: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'b'.",
                "Missing.kt:5:21: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'x'.",
                "Missing.kt:5:41: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'toIndex'.",
            ],
        },
        // An argument beyond the callee's parameters: kotlinc reports the first surplus argument,
        // quoting the function's or constructor's declaration.
        Case {
            file: "TooMany.kt",
            source: "\
fun two(a: Int, b: Int = 0) = a + b
class P(val x: Int)
fun Int.ext(a: Int): Int = a
fun use() { two(1, 2, 3); P(1, 2); 5.ext(1, 2) }
",
            arguments: &[],
            diagnostics: &[
                "TooMany.kt:4:23: error: [TOO_MANY_ARGUMENTS] Too many arguments for 'fun two(a: Int, b: Int = ...): Int'.",
                "TooMany.kt:4:32: error: [TOO_MANY_ARGUMENTS] Too many arguments for 'constructor(x: Int): P'.",
                "TooMany.kt:4:45: error: [TOO_MANY_ARGUMENTS] Too many arguments for 'fun Int.ext(a: Int): Int'.",
            ],
        },
        // Surplus arguments next to a mapping error of another kind, on one function and on a
        // constructor: kotlinc reports both and quotes the declaration in the surplus one.
        Case {
            file: "TooManyAndNamed.kt",
            source: "\
fun one(a: Int) = a
class Q(val x: Int)
fun use() { one(1, 2, b = 3); Q(1, 2, y = 3) }
",
            arguments: &[],
            diagnostics: &[
                "TooManyAndNamed.kt:3:20: error: [TOO_MANY_ARGUMENTS] Too many arguments for 'fun one(a: Int): Int'.",
                "TooManyAndNamed.kt:3:23: error: [NAMED_PARAMETER_NOT_FOUND] No parameter with name 'b' found.",
                "TooManyAndNamed.kt:3:36: error: [TOO_MANY_ARGUMENTS] Too many arguments for 'constructor(x: Int): Q'.",
                "TooManyAndNamed.kt:3:39: error: [NAMED_PARAMETER_NOT_FOUND] No parameter with name 'y' found.",
            ],
        },
        // Type arguments whose count the classifier, typealias, function or constructor does not declare: kotlinc names each one and quotes the declaration.
        Case {
            file: "WrongTypeArgs.kt",
            source: "\
class Box<T>(val t: T)
fun <T> ident(x: T) = x
fun f(b: Box) {}
fun g() = ident<Int, Int>(1)
fun k() = Box<Int, Int>(1)
typealias A<T> = List<T>
fun h(a: A) {}
",
            arguments: &[],
            diagnostics: &[
                "WrongTypeArgs.kt:3:10: error: [WRONG_NUMBER_OF_TYPE_ARGUMENTS] One type argument expected for 'class Box<T> : Any'.",
                "WrongTypeArgs.kt:4:16: error: [WRONG_NUMBER_OF_TYPE_ARGUMENTS] One type argument expected for 'fun <T> ident(x: T): T'.",
                "WrongTypeArgs.kt:5:14: error: [WRONG_NUMBER_OF_TYPE_ARGUMENTS] One type argument expected for 'constructor<T>(t: T): Box<T>'.",
                "WrongTypeArgs.kt:7:10: error: [WRONG_NUMBER_OF_TYPE_ARGUMENTS] One type argument expected for 'typealias A<T> = List<T>'.",
            ],
        },
        // A delegation call with an unknown named argument leaves its required parameters unfilled:
        // kotlinc reports each at the `super` keyword, then the unknown name.
        Case {
            file: "DelegationMissing.kt",
            source: "\
open class A(val x: Int, val y: Int)
class B : A {
    constructor() : super(z = 1)
}
",
            arguments: &[],
            diagnostics: &[
                "DelegationMissing.kt:3:21: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'x'.",
                "DelegationMissing.kt:3:21: error: [NO_VALUE_FOR_PARAMETER] No value passed for parameter 'y'.",
                "DelegationMissing.kt:3:27: error: [NAMED_PARAMETER_NOT_FOUND] No parameter with name 'z' found.",
            ],
        },
        // A reference to an overloaded top-level function that nothing expected narrows: kotlinc
        // reports the ambiguity on the name and lists every candidate.
        Case {
            file: "AmbiguousReference.kt",
            source: "\
fun foo(a: Int) {}
fun foo(a: String) {}
val r = ::foo
fun use(f: (Int) -> Unit) {}
fun g() { use(::foo) }
",
            arguments: &[],
            diagnostics: &[
                "AmbiguousReference.kt:3:11: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "fun foo(a: Int): Unit",
                "fun foo(a: String): Unit",
            ],
        },
        // A supertype's nested classifier is not a member of the qualifier: `D::M` and `E::K` are
        // unresolved, while the inherited inner class `D::In` resolves.
        Case {
            file: "InheritedNestedReference.kt",
            source: "\
open class S { class M; inner class In }
class D : S()
val a = D::M
val b = D::In
interface J { class K }
class E : J
val d = E::K
interface I1 { class N }
interface I2 { class N }
class F : I1, I2
val e = F::N
open class S2 { class Alias; inner class In }
typealias Alias = S2.In
class G : S2()
val g = G::Alias
",
            arguments: &[],
            diagnostics: &[
                "InheritedNestedReference.kt:3:12: error: [UNRESOLVED_REFERENCE] Unresolved reference 'M'.",
                "InheritedNestedReference.kt:7:12: error: [UNRESOLVED_REFERENCE] Unresolved reference 'K'.",
                "InheritedNestedReference.kt:11:12: error: [UNRESOLVED_REFERENCE] Unresolved reference 'N'.",
            ],
        },
        // A reference to a property name that two explicit imports bring in: kotlinc reports the
        // ambiguity on the name and lists each property declaration.
        Case {
            file: "AmbiguousPropertyReference.kt",
            source: "\
import A.p
import B.p
object A { val p: Int = 1 }
object B { val p: String = \"\" }
val r = ::p
",
            arguments: &[],
            diagnostics: &[
                "AmbiguousPropertyReference.kt:5:11: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "val p: Int",
                "val p: String",
            ],
        },
        // An unresolved qualified type is reported at the segment that failed, wherever the type is
        // written: a parameter, a local, a cast, a type argument, a base class or an interface.
        Case {
            file: "QualifiedPositions.kt",
            source: "\
open class S { class M }
class D : S()
object A { object B { class C } }
fun f1(x: D.M) {}
fun f2(x: A.B.Z) {}
fun f3(x: A.Q.C) {}
fun f4(x: Zz.B.C) {}
fun f5(x: kotlin.collections.Nope) {}
fun f6(x: A.A.A) {}
fun g() { val a: D.M? = null; val b: A.Q.C? = null; val c = null as A.B.Z? }
class H : A.Q.C()
interface J
class K : A.Q.C, J
interface L : A.B.Z
val p: List<A.Q.C> = TODO()
",
            arguments: &[],
            diagnostics: &[
                "QualifiedPositions.kt:4:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'M'.",
                "QualifiedPositions.kt:5:15: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Z'.",
                "QualifiedPositions.kt:6:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Q'.",
                "QualifiedPositions.kt:7:11: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Zz'.",
                "QualifiedPositions.kt:8:30: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Nope'.",
                "QualifiedPositions.kt:9:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'A'.",
                "QualifiedPositions.kt:10:20: error: [UNRESOLVED_REFERENCE] Unresolved reference 'M'.",
                "QualifiedPositions.kt:10:40: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Q'.",
                "QualifiedPositions.kt:10:73: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Z'.",
                "QualifiedPositions.kt:11:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Q'.",
                "QualifiedPositions.kt:13:13: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Q'.",
                "QualifiedPositions.kt:14:19: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Z'.",
                "QualifiedPositions.kt:15:15: error: [UNRESOLVED_REFERENCE] Unresolved reference 'Q'.",
            ],
        },
        // Two extension properties that import equally: kotlinc reports the ambiguity on the name
        // and lists every candidate, for a read and for a write.
        Case {
            file: "ExtensionPropertyAmbiguity.kt",
            source: "\
import A.q
import B.q
import A.w
import B.w
object A {
    val String.q: Int get() = 1
    var String.w: Int
        get() = 1
        set(v) {}
}
object B {
    val String.q: Int get() = 2
    var String.w: Int
        get() = 2
        set(v) {}
}
fun f(s: String): Int = s.q
fun g(s: String) { s.w = 1 }
",
            arguments: &[],
            diagnostics: &[
                "ExtensionPropertyAmbiguity.kt:17:27: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "val String.q: Int",
                "val String.q: Int",
                "ExtensionPropertyAmbiguity.kt:18:22: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "var String.w: Int",
                "var String.w: Int",
            ],
        },
        // The same ambiguity under an inferred return type: signature evaluation and the body check
        // both reach it and publish one diagnostic, not an unresolved reference beside it.
        Case {
            file: "InferredAmbiguity.kt",
            source: "\
import A.q
import B.q
object A { val String.q: Int get() = 1 }
object B { val String.q: Int get() = 2 }
fun f(s: String) = s.q
",
            arguments: &[],
            diagnostics: &[
                "InferredAmbiguity.kt:5:22: error: [OVERLOAD_RESOLUTION_AMBIGUITY] Overload resolution ambiguity between candidates:",
                "val String.q: Int",
                "val String.q: Int",
            ],
        },
        // A block body that can reach its end where a value is required: kotlinc reports it at the
        // body's closing brace, for functions, accessors and local functions alike.
        Case {
            file: "NoReturn.kt",
            source: "\
fun plain(): Int {
}
class C {
    val p: Int
        get() {
        }
    fun m(b: Boolean): String {
        if (b) return \"\"
    }
}
fun local() {
    fun inner(): Int {
    }
}
",
            arguments: &[],
            diagnostics: &[
                "NoReturn.kt:2:1: error: [NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY] Missing return statement.",
                "NoReturn.kt:6:9: error: [NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY] Missing return statement.",
                "NoReturn.kt:9:5: error: [NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY] Missing return statement.",
                "NoReturn.kt:13:5: error: [NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY] Missing return statement.",
            ],
        },
        // A `when` used as a value that its branches do not cover: the diagnostic names the
        // branches the subject still needs, or only `else` where none can be named.
        Case {
            file: "Exhaustive.kt",
            source: "\
enum class E { A, B, C }
sealed class S
class S1 : S()
class S2 : S()
fun enumWhen(e: E): Int = when (e) { E.A -> 1 }
fun sealedWhen(s: S): Int = when (s) { is S1 -> 1 }
fun plain(i: Int): Int = when (i) { 1 -> 1 }
fun bool(b: Boolean): Int = when (b) { true -> 1 }
fun nullable(e: E?): Int = when (e) { E.A -> 1; E.B -> 2; E.C -> 3 }
",
            arguments: &[],
            diagnostics: &[
                "Exhaustive.kt:5:27: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add the 'B', 'C' branches or an 'else' branch.",
                "Exhaustive.kt:6:29: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add the 'is S2' branch or an 'else' branch.",
                "Exhaustive.kt:7:26: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add an 'else' branch.",
                "Exhaustive.kt:8:29: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add the 'false' branch or an 'else' branch.",
                "Exhaustive.kt:9:28: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add the 'null' branch or an 'else' branch.",
            ],
        },
        // kotlinc's `usedAsExpression` is syntactic: only a position that uses the value makes a
        // missing `else` an error. A lambda tail, a statement and a loop body never do.
        Case {
            file: "UsedAsExpression.kt",
            source: "\
fun a(b: Boolean, x: Int, l: List<Int>) {
    val v = if (b) 1
    l.forEach { if (b) println(it) }
    l.map { if (b) println(it) }
    run { when (x) { 1 -> println() } }
    for (i in l) if (b) println(i)
    when (x) { 1 -> if (b) println() }
    val w = when (x) { 1 -> if (b) 2 else 3 }
}
",
            arguments: &[],
            diagnostics: &[
                "UsedAsExpression.kt:2:13: error: [INVALID_IF_AS_EXPRESSION] 'if' must have both main and 'else' branches when used as an expression.",
                "UsedAsExpression.kt:8:13: error: [NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add an 'else' branch.",
            ],
        },
        // kotlinc parses a missing then-branch (`else` or `;` right after the condition) and a
        // missing else-branch (`;` right after `else`); used as a value, either is invalid.
        Case {
            file: "EmptyIfBranches.kt",
            source: "\
fun a(b: Boolean, x: Int?) {
    if (x != null) else println()
    if (b);
    val p = if (b) else 1
    val q = if (b) 1 else;
    val r = if (b);
}
",
            arguments: &[],
            diagnostics: &[
                "EmptyIfBranches.kt:4:13: error: [INVALID_IF_AS_EXPRESSION] 'if' must have both main and 'else' branches when used as an expression.",
                "EmptyIfBranches.kt:5:13: error: [INVALID_IF_AS_EXPRESSION] 'if' must have both main and 'else' branches when used as an expression.",
                "EmptyIfBranches.kt:6:13: error: [INVALID_IF_AS_EXPRESSION] 'if' must have both main and 'else' branches when used as an expression.",
            ],
        },
        // The grammar takes any modifier list before `get`/`set`; a getter or setter may carry
        // only a visibility, `inline` and `external`.
        Case {
            file: "AccessorModifiers.kt",
            source: "\
class C {
    var p: Int = 0
        final get
        open set
    var q: Int = 0
        private set
}
",
            arguments: &[],
            diagnostics: &[
                "AccessorModifiers.kt:3:9: error: [WRONG_MODIFIER_TARGET] Modifier 'final' is not applicable to 'getter'.",
                "AccessorModifiers.kt:4:9: error: [WRONG_MODIFIER_TARGET] Modifier 'open' is not applicable to 'setter'.",
            ],
        },
        // An explicit backing field takes no modifier at all.
        Case {
            file: "BackingFieldModifiers.kt",
            source: "\
class A {
    val a: Number
        abstract field = 1
    val b: Number
        const field = 1
}
",
            arguments: &[],
            diagnostics: &[
                "BackingFieldModifiers.kt:3:9: error: [WRONG_MODIFIER_TARGET] Modifier 'abstract' is not applicable to 'backing field'.",
                "BackingFieldModifiers.kt:5:9: error: [WRONG_MODIFIER_TARGET] Modifier 'const' is not applicable to 'backing field'.",
            ],
        },
        // A runtime type test whose target's arguments the operand does not prove.
        Case {
            file: "Erased.kt",
            source: "\
fun f(a: Any, l: List<String>) {
    a is List<String>
    a as? List<Int>
    l is MutableList<String>
    a is Array<String>
}
class G<T>
fun g(a: Any) { a is G<Int> }
",
            arguments: &[],
            diagnostics: &[
                "Erased.kt:2:10: error: [CANNOT_CHECK_FOR_ERASED] Cannot check for instance of erased type 'List<String>'.",
                "Erased.kt:5:10: error: [CANNOT_CHECK_FOR_ERASED] Cannot check for instance of erased type 'Array<String>'.",
                "Erased.kt:8:22: error: [CANNOT_CHECK_FOR_ERASED] Cannot check for instance of erased type 'G<Int>'.",
            ],
        },
        Case {
            file: "Forbidden.kt",
            source: "\
typealias Yes<T> = String
typealias Two<T> = String
fun c1() = Yes<Int>::class
fun c2() = Two<Int, Int>::class
inline fun <reified T> c3() = T<Int>::class
fun s() = java.lang.Integer<Int>.MAX_VALUE
fun p() = (kotlin).collections.listOf(1)
",
            arguments: &["-language-version", "2.5"],
            diagnostics: &forbidden,
        },
        // An anonymous function's grammar takes type parameters and default values; both are rejected
        // by the checker rather than by a syntax error.
        Case {
            file: "AnonymousFunctionParameters.kt",
            source: "\
fun main() {
    val a = fun <T>(x: T): T = x
    val b = fun(x: Int = 1): Int = x
}
",
            arguments: &[],
            diagnostics: &[
                "AnonymousFunctionParameters.kt:2:17: error: [TYPE_PARAMETERS_NOT_ALLOWED] Type parameters are prohibited here.",
                "AnonymousFunctionParameters.kt:3:26: error: [ANONYMOUS_FUNCTION_PARAMETER_WITH_DEFAULT_VALUE] Anonymous functions cannot specify default values for their parameters.",
            ],
        },
    ];

    let krusty = common::krusty_binary();
    let dir =
        std::env::temp_dir().join(format!("krusty_render_error_names_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for case in cases {
        // Recorded kotlinc diagnostics retain the source path, so keep it stable across processes.
        let directory =
            std::path::Path::new("target/test-sources/render-internal-diagnostic-names");
        fs::create_dir_all(directory).unwrap();
        let source = directory.join(case.file);
        fs::write(&source, case.source).expect("write source");
        let location = source.display().to_string();
        let expected = case
            .diagnostics
            .iter()
            .map(|line| line.replacen(case.file, &location, 1))
            .collect::<Vec<_>>();

        let reference_out = dir.join(format!("{}-reference", case.file));
        let mut reference_args = case
            .arguments
            .iter()
            .map(|argument| (*argument).to_string())
            .collect::<Vec<_>>();
        reference_args.extend([
            "-Xrender-internal-diagnostic-names".to_string(),
            "-no-reflect".to_string(),
            "-d".to_string(),
            reference_out.display().to_string(),
            location.clone(),
        ]);
        let (reference_code, reference_stderr) =
            common::byte_dump::with_recorded_diagnostics(|| {
                common::kotlinc_compile(&reference_args).expect("reference compiler unavailable")
            });
        assert_eq!(reference_code, 1, "{}", case.file);
        assert_eq!(
            source_ledger(reference_stderr.as_bytes(), case.source),
            expected,
            "{}: reference diagnostics",
            case.file
        );

        let krusty_out = dir.join(format!("{}-krusty", case.file));
        let result = Command::new(&krusty)
            .args(case.arguments)
            .args(["-Xrender-internal-diagnostic-names", "-no-reflect", "-d"])
            .arg(&krusty_out)
            .arg(&source)
            .output()
            .expect("run krusty");
        assert_eq!(result.status.code(), Some(1), "{}", case.file);
        assert_eq!(
            source_ledger(&result.stderr, case.source),
            expected,
            "{}: krusty diagnostics",
            case.file
        );
        assert_eq!(result.stdout, b"", "{}", case.file);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn written_value_mismatches_on_literals_point_to_the_equals_sign() {
    let source = "\
package model.nested
import kotlin.reflect.KClass
class A
class B
val reference: KClass<B> = A::class
fun assign() {
    var value = object {}
    value = object {}
}
";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("WrittenForms.kt", source)],
        &[common::stdlib_jar(), common::jdk_modules()],
        &[
            "-Xrender-internal-diagnostic-names".to_owned(),
            "-no-reflect".to_owned(),
        ],
    );
    let expected = vec![
        common::CompilerError {
            file: "WrittenForms.kt".to_owned(),
            line: 5,
            column: 26,
            message: "[INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'KClass<B>', actual 'KClass<A>'.".to_owned(),
        },
        common::CompilerError {
            file: "WrittenForms.kt".to_owned(),
            line: 8,
            column: 11,
            message: "[ASSIGNMENT_TYPE_MISMATCH] Assignment type mismatch: actual type is 'model.nested.<anonymous>', but 'model.nested.<anonymous>' was expected.".to_owned(),
        },
    ];
    assert_eq!(result.reference_code, 1);
    assert_eq!(result.krusty_code, 1);
    assert_eq!(common::compiler_errors(&result.reference_stderr), expected);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), expected);
    assert!(result.krusty_stdout.is_empty());
}

#[test]
fn denied_property_type_tests_report_the_unstable_read() {
    let source = "\
class Properties {
    var mutable: Any = \"OK\"
    val custom: Any get() = \"OK\"
    val stable: Any = \"OK\"
}

fun consume(value: String) = value
fun use(p: Properties) {
    if (p.mutable is String) p.mutable.length
    if (p.custom is String) p.custom.length
    if (p.stable is String) p.stable.length
    if (p.mutable is String) consume(p.mutable)
}
";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("DeniedPropertyTypeTests.kt", source)],
        &[common::stdlib_jar(), common::jdk_modules()],
        &[
            "-Xrender-internal-diagnostic-names".to_owned(),
            "-no-reflect".to_owned(),
        ],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    let diagnostics = reference
        .iter()
        .map(|report| {
            (
                report.line,
                report.column,
                report.message.split_once(']').map(|(name, _)| name),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostics,
        [
            (9, 30, Some("[SMARTCAST_IMPOSSIBLE")),
            (10, 29, Some("[SMARTCAST_IMPOSSIBLE")),
            (12, 38, Some("[SMARTCAST_IMPOSSIBLE")),
        ]
    );
    assert_eq!(result.reference_code, 1);
    assert_eq!(result.krusty_code, 1);
    assert_eq!(common::compiler_errors(&result.krusty_stderr), reference);
    assert!(result.krusty_stdout.is_empty());
}
