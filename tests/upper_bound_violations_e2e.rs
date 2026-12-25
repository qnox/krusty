//! kotlinc's `UPPER_BOUND_VIOLATED` (`FirUpperBoundViolatedChecker`): a type argument outside its
//! parameter's declared upper bounds, substituted with the arguments of the same application. The
//! message names the parameter with its owner, numbers same-named type parameters (`T#1`, `T#2`),
//! and writes several bounds as their intersection.

use super::common;

/// Compile `source` with both compilers, passing `args` to each, and require the same complete
/// errors and warnings, which must also be `errors` and no warnings.
fn assert_matches_kotlinc(source: &str, args: &[&str], errors: &[String]) {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Bounds.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty_errors = common::compiler_errors(&krusty_output);
    let kotlinc_errors = common::compiler_errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    let krusty_warnings = common::compiler_warnings(&krusty_output);
    let kotlinc_warnings = common::compiler_warnings(&result.reference_stderr);
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    let rendered = kotlinc_errors
        .iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect::<Vec<_>>();
    assert_eq!(rendered, errors);
    assert!(kotlinc_warnings.is_empty());
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

/// `type argument is not within its bounds` for `parameter` (with its owner), `bound`, `actual`.
fn violation(position: &str, parameter: &str, bound: &str, actual: &str) -> String {
    format!(
        "{position}: type argument is not within its bounds: type parameter '{parameter}' must be \
         subtype of '{bound}', but actual: '{actual}'."
    )
}

fn b_violation(position: &str, actual: &str) -> String {
    violation(position, "T (of class B<T : Number>)", "Number", actual)
}

const DECLARATIONS: &str = "\
class B<T : Number>
class C<T : Number, U : CharSequence>
interface I<T : Comparable<T>>
interface J<X : J<X>>
interface X
interface Y
class M<T> where T : X, T : Y
object XO : X
class G<in T : Number>
val v1: B<String>? = null
val v2: C<String, Int>? = null
val v3: List<B<String>>? = null
val v4: Array<B<String>>? = null
val v5: B<*>? = null
val v6: B<out String>? = null
val v7: B<in String>? = null
val v8: B<Int?>? = null
val v9: B<Nothing>? = null
val v10: ((B<String>) -> B<String>)? = null
val v11: M<XO>? = null
val v12: Enum<String>? = null
val v13: G<Any>? = null
fun h(x: B<String>): B<Any>? = null
fun B<String>.ext() {}
class D : I<Any>
class Q : J<Q>
class R : J<Q>
abstract class P<T : Number> : List<B<T>>
abstract class P2 : Comparable<B<String>>
open class Base<T : Number>
class Sub : Base<String>()
class Ctor(val b: B<String>)
class E<T : B<String>>
class E2<T> where T : List<B<String>>
";

#[test]
fn declared_types_supertypes_and_classifier_bounds_are_checked() {
    assert_matches_kotlinc(
        DECLARATIONS,
        &[],
        &[
            b_violation("10:11", "String"),
            violation(
                "11:11",
                "T (of class C<T : Number, U : CharSequence>)",
                "Number",
                "String",
            ),
            violation(
                "11:19",
                "U (of class C<T : Number, U : CharSequence>)",
                "CharSequence",
                "Int",
            ),
            b_violation("12:16", "String"),
            b_violation("13:17", "String"),
            b_violation("15:11", "String"),
            b_violation("16:11", "String"),
            b_violation("17:11", "Int?"),
            b_violation("19:14", "String"),
            b_violation("19:28", "String"),
            violation("20:12", "T (of class M<T : X, Y>)", "X & Y", "XO"),
            violation(
                "21:15",
                "E (of class Enum<E : Enum<E>>)",
                "Enum<String>",
                "String",
            ),
            violation("22:12", "T (of class G<in T : Number>)", "Number", "Any"),
            b_violation("23:12", "String"),
            b_violation("23:24", "Any"),
            b_violation("24:7", "String"),
            violation(
                "25:13",
                "T (of interface I<T : Comparable<T>>)",
                "Comparable<Any>",
                "Any",
            ),
            b_violation("29:34", "String"),
            violation("31:18", "T (of class Base<T : Number>)", "Number", "String"),
            b_violation("32:21", "String"),
            b_violation("33:15", "String"),
            b_violation("34:30", "String"),
        ],
    );
}

#[test]
fn written_supertype_bounds_survive_implicit_and_rejected_hierarchy_edges() {
    let source = r#"interface Bound<T : Number>
enum class EnumWithBound : Bound<String> { Entry }
open class Base<T : Number>
interface Other<T : Number>
abstract class Mixed : Bound<String>, Base<String>(), Other<String>
abstract class Invalid : Missing, Bound<String>
"#;
    assert_matches_kotlinc(
        source,
        &[],
        &[
            violation(
                "2:34",
                "T (of interface Bound<T : Number>)",
                "Number",
                "String",
            ),
            violation(
                "5:30",
                "T (of interface Bound<T : Number>)",
                "Number",
                "String",
            ),
            violation("5:44", "T (of class Base<T : Number>)", "Number", "String"),
            violation(
                "5:61",
                "T (of interface Other<T : Number>)",
                "Number",
                "String",
            ),
            "6:26: unresolved reference 'Missing'.".to_owned(),
            violation(
                "6:41",
                "T (of interface Bound<T : Number>)",
                "Number",
                "String",
            ),
        ],
    );
}

#[test]
fn parenless_superclass_and_adjacent_interfaces_keep_their_alias_spellings() {
    let source = r#"open class Base<T : Number>
interface Left<T : CharSequence>
interface Right<T : Number>
typealias BaseAlias<T> = Base<T>
typealias LeftAlias<T> = Left<T>
typealias RightAlias<T> = Right<T>
abstract class Mixed : LeftAlias<Int>, BaseAlias<String>, RightAlias<String> {
    constructor() : super()
}
"#;
    let errors = [
        (
            "7:34",
            "interface Left<T : CharSequence>",
            "CharSequence",
            "Int",
        ),
        ("7:50", "class Base<T : Number>", "Number", "String"),
        ("7:70", "interface Right<T : Number>", "Number", "String"),
    ]
    .map(|(position, owner, bound, actual)| {
        format!(
            "{position}: [UPPER_BOUND_VIOLATED_IN_TYPEALIAS_EXPANSION] Type argument is not \
             within its bounds: type parameter 'T (of {owner})' must be subtype of '{bound}', \
             but actual: '{actual}'."
        )
    });
    assert_matches_kotlinc(source, &["-Xrender-internal-diagnostic-names"], &errors);
}

const TYPE_PARAMETER_ARGUMENTS: &str = "\
class B<T : Number>
interface I<T : Comparable<T>>
interface In2<X> { fun g(x: B<X>) }
class Outer<T> { fun f(x: B<T>) {} }
fun <T> p(x: B<T>) {}
fun <T : String> q(x: B<T>) {}
fun <T, U : T> two(x: B<U>) {}
fun <T> x(a: I<T>) {}
val <T> List<T>.pp: B<T>? get() = null
class B2<T : Number> {
    fun <T> m(x: B2<T>) {}
}
";

/// A type-parameter argument names its owner, and same-named parameters are numbered in the order
/// the bound, the argument, and the checked parameter mention them.
#[test]
fn type_parameter_arguments_name_and_number_their_owners() {
    let b2 = |position: &str, actual: &str| {
        violation(position, "T#2 (of class B<T : Number>)", "Number", actual)
    };
    assert_matches_kotlinc(
        TYPE_PARAMETER_ARGUMENTS,
        &[],
        &[
            b_violation("3:31", "X (of interface In2<X>)"),
            b2("4:29", "T#1 (of class Outer<T>)"),
            b2("5:16", "T#1 (of fun <T> p)"),
            b2("6:25", "T#1 (of fun <T : String> q)"),
            b_violation("7:25", "U (of fun <T, U : T> two)"),
            violation(
                "8:16",
                "T#2 (of interface I<T : Comparable<T>>)",
                "Comparable<T#1 (of fun <T> x)>",
                "T#1 (of fun <T> x)",
            ),
            b2("9:23", "T#1 (of val <T> List<T>.pp)"),
            violation(
                "11:21",
                "T#2 (of class B2<T : Number>)",
                "Number",
                "T#1 (of fun <T> m)",
            ),
        ],
    );
}

const BODIES_AND_OPERATORS: &str = "\
class B<T : Number>
interface I<T : Comparable<T>>
fun locals() {
    val l: B<String>? = null
    val k = object : I<Any> {}
    val lam = { x: B<String> -> }
    fun <L : List<B<String>>> local() {}
    class LC<T : B<String>>
}
fun cast(a: Any) = a as B<String>
fun safeCast(a: Any) = a as? B<String>
fun nestedCast(a: Any) = a as List<B<String>>
fun test(a: Any) = a is B<String>
fun negatedTest(a: Any) = a !is B<String>
fun branch(a: Any) = when (a) { is B<String> -> 1; !is List<B<String>> -> 2; else -> 3 }
fun <T : B<String>> r() {}
fun <T> s() where T : B<String> {}
fun <T : List<B<String>>> nb() {}
val <T : B<String>> T.px: Int get() = 1
fun localBound() {
    fun <L : B<String>> local() {}
}
";

const STRICT_TYPE_OPERATOR_BOUNDS: &str =
    "ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds";

fn body_and_operator_violations(strict: bool) -> Vec<String> {
    let erased = |position: &str, ty: &str| {
        format!("{position}: cannot check for instance of erased type '{ty}'.")
    };
    [
        (true, b_violation("4:14", "String")),
        (
            true,
            violation(
                "5:24",
                "T (of interface I<T : Comparable<T>>)",
                "Comparable<Any>",
                "Any",
            ),
        ),
        (true, b_violation("6:22", "String")),
        (true, b_violation("7:21", "String")),
        (true, b_violation("8:20", "String")),
        (strict, b_violation("10:27", "String")),
        (strict, b_violation("11:32", "String")),
        (true, b_violation("12:38", "String")),
        (true, erased("13:25", "B<String>")),
        (strict, b_violation("13:27", "String")),
        (true, erased("14:33", "B<String>")),
        (strict, b_violation("14:35", "String")),
        (true, erased("15:36", "B<String>")),
        (strict, b_violation("15:38", "String")),
        (true, erased("15:56", "List<B<String>>")),
        (true, b_violation("15:63", "String")),
        (strict, b_violation("16:12", "String")),
        (strict, b_violation("17:25", "String")),
        (true, b_violation("18:17", "String")),
        (strict, b_violation("19:12", "String")),
        (strict, b_violation("21:16", "String")),
    ]
    .into_iter()
    .filter_map(|(enabled, diagnostic)| enabled.then_some(diagnostic))
    .collect()
}

/// The strict feature also checks the outermost application in type operators and callable bounds.
#[test]
fn type_operators_and_callable_bounds_follow_the_release_default() {
    let release = krusty::kotlin_version::environment_release();
    let strict = krusty::features::LangFeatures::for_release_default(release)
        .has(STRICT_TYPE_OPERATOR_BOUNDS);
    assert_matches_kotlinc(
        BODIES_AND_OPERATORS,
        &[],
        &body_and_operator_violations(strict),
    );
}

#[test]
fn forbidding_feature_checks_type_operators_and_callable_bounds() {
    let option = format!("-XXLanguage:+{STRICT_TYPE_OPERATOR_BOUNDS}");
    assert_matches_kotlinc(
        BODIES_AND_OPERATORS,
        &[&option],
        &body_and_operator_violations(true),
    );
}

const BODYLESS_MEMBERS: &str = "\
class B<T : Number>
interface In {
    val p: B<String>
    fun f(x: B<String>): B<String>
    val <T> List<T>.e: B<T>
    fun B<String>.r()
}
abstract class Ab {
    abstract val q: B<String>
    abstract fun g(vararg x: B<String>)
    abstract var List<B<String>>.w: Int
}
";

/// An abstract or interface member has no body to check, but its declared types are checked
/// like any other declaration's.
#[test]
fn bodyless_members_check_their_declared_types() {
    assert_matches_kotlinc(
        BODYLESS_MEMBERS,
        &[],
        &[
            b_violation("3:14", "String"),
            b_violation("4:16", "String"),
            b_violation("4:28", "String"),
            violation(
                "5:26",
                "T#2 (of class B<T : Number>)",
                "Number",
                "T#1 (of val <T> List<T>.e)",
            ),
            b_violation("6:11", "String"),
            b_violation("9:23", "String"),
            b_violation("10:32", "String"),
            b_violation("11:25", "String"),
        ],
    );
}

/// A separately compiled module publishes the bound in Kotlin metadata. The consumer must read
/// that provider-normalized declaration rather than accepting the argument because no source AST
/// is present in this compilation.
#[test]
fn dependency_classifier_bounds_are_checked_from_metadata() {
    let dependency = common::kotlinc_lib_out(&[(
        "Dependency.kt",
        "package dependency\nclass Box<T : Number>\n",
    )])
    .expect("kotlinc builds the upper-bound dependency");
    let source = "import dependency.Box\nval bad: Box<String>? = null\n";
    let result =
        common::compiler_diagnostics(&[("Use.kt", source)], &[dependency, common::stdlib_jar()]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let expected = [common::CompilerError {
        file: "Use.kt".to_string(),
        line: 2,
        column: 14,
        message: "type argument is not within its bounds: type parameter 'T (of class Box<T : Number>)' must be subtype of 'Number', but actual: 'String'.".to_string(),
    }];
    assert_ne!(
        result.reference_code, 0,
        "kotlinc accepted the invalid dependency use"
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr), expected);
    assert_ne!(
        result.krusty_code, 0,
        "krusty accepted the invalid dependency use"
    );
    assert_eq!(common::compiler_errors(&krusty_output), expected);
}

const KT49752_RECURSIVE_BOUNDS: &str = r#"abstract class Interpreter<IS, TS, SELF>
        where IS : Interpreter.Intermediary<SELF>,
              TS : Interpreter.Terminal<SELF>,
              SELF : Interpreter<IS, TS, SELF> {
    sealed interface Step<INTERPRETER>
            where INTERPRETER : Interpreter<out Intermediary<INTERPRETER>, out Terminal<INTERPRETER>, INTERPRETER>
    interface Intermediary<INTERPRETER> : Step<INTERPRETER>
            where INTERPRETER : Interpreter<out Intermediary<INTERPRETER>, out Terminal<INTERPRETER>, INTERPRETER>
    interface Terminal<INTERPRETER> : Step<INTERPRETER>
            where INTERPRETER : Interpreter<out Intermediary<INTERPRETER>, out Terminal<INTERPRETER>, INTERPRETER>
    abstract fun next(currentStep: IS): () -> Step<SELF>
}

sealed interface BaseTerminal<I : Interpreter<*, out BaseTerminal<I>, I>> : Interpreter.Terminal<I> {
    data class Success<I : Interpreter<*, out BaseTerminal<I>, I>>(
        val result: Int
    ) : BaseTerminal<I>
}

class CountingInterpreter : Interpreter<CountingInterpreter.Intermediary, BaseTerminal.Success<CountingInterpreter>, CountingInterpreter>() {
    sealed interface Intermediary : Interpreter.Intermediary<CountingInterpreter> {
        data class KeepCounting(
            val togo: Int
        ) : Intermediary
    }
    var count = 0
    override fun next(
        currentStep: Intermediary
    ): () -> Step<CountingInterpreter> = {
        when (currentStep) {
            is Intermediary.KeepCounting -> if (currentStep.togo == 0) {
                BaseTerminal.Success(count)
            } else {
                count++
                Intermediary.KeepCounting(currentStep.togo - 1)
            }
        }
    }
}

fun box(): String {
    val interpreter = CountingInterpreter()
    var step: Interpreter.Step<CountingInterpreter> = CountingInterpreter.Intermediary.KeepCounting(1)
    while (step is CountingInterpreter.Intermediary) {
        step = interpreter.next(step).invoke()
    }
    return if ((step as BaseTerminal.Success<CountingInterpreter>).result == 1) "OK"  else "NOK"
}
"#;

/// Recursive F-bounds with use-site projections are valid: neither compiler emits a diagnostic.
/// This is the complete Kotlin `sealed/kt49752.kt` regression rather than a synthetic approximation.
#[test]
fn recursive_projected_bounds_from_kt49752_are_accepted() {
    assert_matches_kotlinc(KT49752_RECURSIVE_BOUNDS, &[], &[]);
}

const CALLS: &str = "\
class B<T : Number>
fun <T : Number> g() {}
fun <T : Number> f(x: T) {}
fun <T : Number> f2(x: Int) {}
fun <T : Number> f3(x: List<T>) {}
fun <T : Number> f4(): T = TODO()
fun <T : Comparable<T>> cmp() {}
class Box<T : Number>(val t: T)
fun use() {
    g<String>()
    f<String>(\"\")
    f2<String>(1)
    f3<String>(listOf(\"\"))
    val z = f4<String>()
    cmp<Any>()
    B<String>()
    Box<String>(\"\")
    val r = B<String>::toString
    val l = listOf<B<String>>()
    val m = mapOf<String, B<String>>()
}
";

/// A call's explicit type arguments are checked against its candidate's bounds; a call that also
/// passes value arguments reports that candidate as inapplicable at the callee.
#[test]
fn call_type_arguments_and_callable_references_are_checked() {
    let function = |position: &str, owner: &str, bound: &str, actual: &str| {
        violation(position, &format!("T (of {owner})"), bound, actual)
    };
    let inapplicable =
        |position: &str, display: &str| format!("{position}: inapplicable candidate(s): {display}");
    assert_matches_kotlinc(
        CALLS,
        &[],
        &[
            function("10:7", "fun <T : Number> g", "Number", "String"),
            inapplicable("11:5", "fun <T : Number> f(x: T): Unit"),
            function("11:7", "fun <T : Number> f", "Number", "String"),
            inapplicable("12:5", "fun <T : Number> f2(x: Int): Unit"),
            function("12:8", "fun <T : Number> f2", "Number", "String"),
            inapplicable("13:5", "fun <T : Number> f3(x: List<T>): Unit"),
            function("13:8", "fun <T : Number> f3", "Number", "String"),
            function("14:16", "fun <T : Number> f4", "Number", "String"),
            function(
                "15:9",
                "fun <T : Comparable<T>> cmp",
                "Comparable<Any>",
                "Any",
            ),
            b_violation("16:7", "String"),
            inapplicable("17:5", "constructor<T : Number>(t: T): Box<T>"),
            function("17:9", "class Box<T : Number>", "Number", "String"),
            b_violation("18:15", "String"),
            b_violation("19:22", "String"),
            b_violation("20:29", "String"),
        ],
    );
}

const CONSTRUCTOR_CALLS: &str = "\
class Two<T : Number>(val t: T) { constructor(s: String, t: T) : this(t) }
class Opt<T : Number>(val t: T? = null)
fun use() {
    Two<String>(\"\")
    Two<String>(\"\", \"\")
    Opt<String>()
    Opt<String>(null)
}
";

/// A constructor call's explicit type arguments reject the constructor its arguments select,
/// before those arguments are inferred against it.
#[test]
fn constructor_type_arguments_reject_the_selected_constructor() {
    let two =
        |position: &str| violation(position, "T (of class Two<T : Number>)", "Number", "String");
    let opt =
        |position: &str| violation(position, "T (of class Opt<T : Number>)", "Number", "String");
    assert_matches_kotlinc(
        CONSTRUCTOR_CALLS,
        &[],
        &[
            "4:5: inapplicable candidate(s): constructor<T : Number>(t: T): Two<T>".to_string(),
            two("4:9"),
            "5:5: inapplicable candidate(s): constructor<T : Number>(s: String, t: T): Two<T>"
                .to_string(),
            two("5:9"),
            opt("6:9"),
            "7:5: inapplicable candidate(s): constructor<T : Number>(t: T? = ...): Opt<T>"
                .to_string(),
            opt("7:9"),
        ],
    );
}

const ALIASES: &str = "\
class B<T : Number>
typealias BL<X> = List<B<X>>
typealias BA<X> = B<X>
typealias BS = B<String>
typealias LBS = List<BS>
typealias LB2<X> = List<B<String>>
typealias M<X> = Map<X, B<X>>
typealias W<X> = B<List<X>>
typealias BB<X> = B<B<X>>
typealias N<X> = List<List<B<X>>>
val a1: BL<String>? = null
val a2: List<BS>? = null
val a3: LBS? = null
val a4: BA<BA<String>>? = null
val a5: LB2<Int>? = null
val a6: M<String>? = null
val a7: W<Int>? = null
val a8: BB<String>? = null
val a9: N<String>? = null
val a10: N<Int>? = null
val a11: BB<Int>? = null
fun f(x: BL<String>): BA<String>? = null
";

/// Alias applications also check nested classifiers supplied by the expansion. A violation points
/// to the written argument when available, or to the alias reference.
#[test]
fn typealias_declarations_and_applications_are_checked_through_their_expansion() {
    let release = krusty::kotlin_version::environment_release();
    let strict = krusty::features::LangFeatures::for_release_default(release)
        .has("DontIgnoreUpperBoundViolatedOnImplicitArguments");
    let mut errors = vec![
        b_violation("4:18", "String"),
        b_violation("5:22", "String"),
        b_violation("6:27", "String"),
        b_violation("11:12", "String"),
        b_violation("12:14", "String"),
        b_violation("14:12", "B<String>"),
        b_violation("14:15", "String"),
        b_violation("16:11", "String"),
        b_violation("17:9", "List<Int>"),
        b_violation("18:9", "B<String>"),
        b_violation("18:12", "String"),
        b_violation("19:11", "String"),
        b_violation("21:10", "B<Int>"),
        b_violation("22:13", "String"),
        b_violation("22:26", "String"),
    ];
    if strict {
        errors.insert(7, b_violation("15:9", "String"));
        errors.insert(5, b_violation("13:9", "String"));
    }
    assert_matches_kotlinc(ALIASES, &[], &errors);
}

#[test]
fn nested_alias_bounds_follow_the_implicit_argument_feature() {
    let source = "\
package bounds
class B<T : Number>
typealias Hidden<X> = List<B<List<X>>>
typealias Projected<X> = List<B<X>>
typealias Leaf<X> = B<X>
typealias NestedAlias<X> = List<Leaf<X>>
val hidden: (bounds.Hidden<Int>)? = null
val nested: List<Hidden<Int>?>? = null
val explicit: Projected<out  List<String>?>? = null
val nestedAlias: NestedAlias<String>? = null
";
    let args = [
        "-Xreport-all-warnings",
        "-Xrender-internal-diagnostic-names",
    ]
    .map(str::to_owned);
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Bounds.kt", source)],
        &[common::stdlib_jar()],
        &args,
    );
    let output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let warnings = common::compiler_warnings(&result.reference_stderr);
    let errors = common::compiler_errors(&result.reference_stderr);
    let release = krusty::kotlin_version::environment_release();
    let strict = krusty::features::LangFeatures::for_release_default(release)
        .has("DontIgnoreUpperBoundViolatedOnImplicitArguments");
    assert_eq!(
        (errors.len(), warnings.len()),
        if strict { (4, 0) } else { (2, 2) }
    );
    assert_eq!(common::compiler_errors(&output), errors, "{output}");
    assert_eq!(common::compiler_warnings(&output), warnings, "{output}");
    let diagnostic_ranges = |stderr: &str| {
        stderr
            .lines()
            .filter(|line| line.trim_start().starts_with('^'))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        diagnostic_ranges(&output),
        diagnostic_ranges(&result.reference_stderr),
        "{output}"
    );
    assert_ne!(result.reference_code, 0);
    assert_ne!(result.krusty_code, 0);
}

const STABLE_NESTED_ALIASES: &str = "\
class B<T : Number>
class Host {
    typealias Bad = B<String>
}
object Registry {
    typealias AlsoBad = B<String>
}
";

/// A nested alias retained on a stable class/object is checked from its Pass-1 declaration identity
/// even when no source use applies it.
#[test]
fn stable_nested_typealias_declarations_are_checked() {
    assert_matches_kotlinc(
        STABLE_NESTED_ALIASES,
        &["-XXLanguage:+NestedTypeAliases"],
        &[b_violation("3:23", "String"), b_violation("6:27", "String")],
    );
}

/// A local function with type parameters is resolved twice, erased for the lifted callable and
/// with its own parameter identities. Only the semantic view reports, so a violation appears once
/// and a bound naming a sibling type parameter is not read through its erasure.
const LOCAL_FUNCTION_BOUNDS: &str = "\
class B<T : Number>
interface Collecting<A>
class Creator<A, C : Collecting<A>>
fun test() {
    fun <S : String> violating(f: B<S>) {}
    fun <P, D : Collecting<P>> sibling(f: Creator<P, D>) {}
}
";

#[test]
fn local_function_bounds_are_reported_once_and_read_through_sibling_parameters() {
    assert_matches_kotlinc(
        LOCAL_FUNCTION_BOUNDS,
        &[],
        &[b_violation("5:37", "S (of fun <S : String> violating)")],
    );
}
