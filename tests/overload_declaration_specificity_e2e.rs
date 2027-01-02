//! A non-generic candidate outranks a generic one only as a TIEBREAKER — after neither is more
//! specific by parameter types.
//!
//! `of(Class<T>)` and `of(Type)` are both applicable to a `Class<Resp>` argument, and Java's
//! `Class<T>` implements `Type`. Kotlin decides this by the parameters and selects the first,
//! binding `T = Resp`. krusty dropped every generic candidate as soon as any concrete one was
//! applicable, so it selected `of(Type)` — whose result is `Arg<?>` and carries no element type.
//!
//! The damage travels: `Argument.of(Resp::class.java)` typed as `Argument<out Any!>` makes a
//! surrounding `exchange(...).awaitSingle().body()` produce `Any?`, so an enclosing
//! `HttpResponse.ok(...)` yields `MutableHttpResponse<out Any>` against a declared
//! `HttpResponse<Resp>`. One overload choice cost a corpus module two separate errors.

use super::common;

const JAVA: &[(&str, &str)] = &[(
    "Arg.java",
    "package arg;\n\
     import java.lang.reflect.Type;\n\
     public final class Arg<T> {\n\
     \x20 public static <T> Arg<T> of(Class<T> type) { return null; }\n\
     \x20 public static Arg<?> of(Type type) { return null; }\n\
     }\n",
)];

fn assert_both_accept(user: &str, what: &str) {
    let java = JAVA
        .iter()
        .map(|(name, source)| ((*name).into(), (*source).into()))
        .collect::<Vec<(String, String)>>();
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac must compile the overload fixture");
    let classpath = [library.clone(), common::stdlib_jar(), common::jdk_modules()];
    let result = common::compiler_diagnostics(&[("Use.kt", user)], &classpath);
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (0, ""),
        "kotlinc rejected the {what} fixture"
    );
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (0, ""),
        "krusty must accept the exact source kotlinc accepts for {what}"
    );
}

const PRELUDE: &str = "import arg.Arg\nclass Resp(val v: String = \"\")\n";

/// The generic candidate is more specific by parameter type, so genericity never gets to decide.
#[test]
fn a_generic_candidate_wins_when_its_parameter_is_more_specific() {
    assert_both_accept(
        &format!("{PRELUDE}fun use(): Arg<Resp> = Arg.of(Resp::class.java)\n"),
        "a more specific generic candidate",
    );
}

/// The selected overload really binds its type argument — the result is usable where `Arg<Resp>` is
/// required, not merely where `Arg<*>` is.
#[test]
fn the_selected_overload_binds_its_type_argument() {
    assert_both_accept(
        &format!(
            "{PRELUDE}fun take(a: Arg<Resp>): String = a.toString()\n\
             fun use(): String = take(Arg.of(Resp::class.java))\n"
        ),
        "the bound type argument",
    );
}

/// Control: with an argument that is not a `Class`, only the supertype candidate applies and it
/// must still be selected.
#[test]
fn the_supertype_candidate_is_still_selected_when_it_is_the_only_fit() {
    assert_both_accept(
        &format!("{PRELUDE}fun use(t: java.lang.reflect.Type): Arg<*> = Arg.of(t)\n"),
        "the supertype candidate alone",
    );
}

/// Control: an explicit type argument already worked and must keep working.
#[test]
fn an_explicit_type_argument_still_selects_the_generic_candidate() {
    assert_both_accept(
        &format!("{PRELUDE}fun use(): Arg<Resp> = Arg.of<Resp>(Resp::class.java)\n"),
        "an explicit type argument",
    );
}

/// Control: the tiebreaker itself survives. `@JvmName` keeps the equally erased source overloads
/// physically distinct so the runtime result proves that the non-generic declaration was selected.
#[test]
fn a_concrete_candidate_still_wins_an_equally_specific_pair() {
    const SRC: &str = "@kotlin.jvm.JvmName(\"genericPick\")\n\
        fun <T> pick(value: T): String = \"generic\"\n\
        fun pick(value: Any): String = \"concrete\"\n\
        fun box(): String = if (pick(Any()) == \"concrete\") \"OK\" else \"wrong overload\"\n";
    let result = common::compiler_diagnostics(&[("Main.kt", SRC)], &[]);
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (0, ""),
        "kotlinc rejected the equally-specific pair"
    );
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (0, ""),
        "an equally specific concrete candidate must still be selected"
    );
    assert_eq!(common::kotlinc_box_result(SRC), "OK");
    common::expect_box_ok_with_stdlib(SRC, "ConcreteGenericTiebreak");
}

/// Kotlin ranks the element call by the declaration's element type and the spread call by its array
/// type. The bounded generic declaration is more specific in both forms, including through the
/// array's covariance.
#[test]
fn a_spread_vararg_keeps_its_array_shape() {
    const SRC: &str = "@kotlin.jvm.JvmName(\"genericPick\")\n\
        fun <T : CharSequence> pick(vararg values: T): String = \"generic\"\n\
        fun pick(vararg values: Any): String = \"concrete\"\n\
        fun box(): String {\n\
            if (pick(\"x\") != \"generic\") return \"element chose concrete\"\n\
            if (pick(*arrayOf(\"x\")) != \"generic\") return \"spread chose concrete\"\n\
            return \"OK\"\n\
        }\n";
    let result = common::compiler_diagnostics(&[("Main.kt", SRC)], &[]);
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (0, ""),
        "kotlinc must accept the exact spread-vararg fixture"
    );
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (0, ""),
        "krusty must accept the exact spread-vararg fixture"
    );
    assert_eq!(common::kotlinc_box_result(SRC), "OK");
    common::expect_box_ok_with_stdlib(SRC, "SpreadVarargGenericTiebreak");
}

/// Control: INCOMPARABLE parameters are not a reason to keep the generic candidate. Two unrelated
/// SAM interfaces — the `Executable` / `ThrowingSupplier<T>` pair every assertion library has — are
/// decided by the tiebreaker, and the non-generic one wins. Being merely not-covered by a concrete
/// candidate must not promote a generic one; only being strictly more specific may.
#[test]
fn an_incomparable_generic_candidate_still_loses_to_the_concrete_one() {
    let java = vec![(
        "Sam.java".to_string(),
        "package sam;\n\
         public final class Sam {\n\
         \x20 public interface Executable { void execute() throws Throwable; }\n\
         \x20 public interface ThrowingSupplier<T> { T get() throws Throwable; }\n\
         \x20 public static String run(Executable e) { return \"plain\"; }\n\
         \x20 public static <T> T run(ThrowingSupplier<T> s) { return null; }\n\
         }\n"
        .to_string(),
    )];
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac must compile the SAM fixture");
    let classpath = [library.clone(), common::stdlib_jar(), common::jdk_modules()];
    let result = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "import sam.Sam\n\
             fun use(): String = Sam.run { println(1) }\n",
        )],
        &classpath,
    );
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (0, ""),
        "kotlinc rejected the incomparable-SAM fixture"
    );
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (0, ""),
        "the non-generic SAM overload must still be selected"
    );
}

#[test]
fn rejected_numeric_receivers_report_the_most_specific_overloads() {
    let source = r#"
fun Long.signed() {}
fun Int.signed() {}
fun ULong.unsigned() {}
fun UInt.unsigned() {}
fun Float.floating() {}
fun Double.floating() {}
fun UInt.mixed() {}
fun Byte.mixed() {}
fun Byte.narrow() {}
fun Short.narrow() {}
fun UByte.narrowUnsigned() {}
fun UShort.narrowUnsigned() {}

fun rejected(value: String) {
    value.signed()
    value.unsigned()
    value.floating()
    value.mixed()
    value.narrow()
    value.narrowUnsigned()
}
"#;
    let outcome = common::compiler_diagnostics(&[("ReceiverSpecificity.kt", source)], &[]);
    assert_eq!(outcome.reference_code, 1, "{}", outcome.reference_stderr);
    assert_eq!(outcome.krusty_code, 1, "{}", outcome.krusty_stderr);
    let diagnostics = common::compiler_errors(&outcome.reference_stderr);
    let selected = ["Int", "UInt", "Double", "Byte", "Short", "UShort"];
    assert_eq!(diagnostics.len(), selected.len(), "{diagnostics:?}");
    for (diagnostic, classifier) in diagnostics.iter().zip(selected) {
        assert!(
            diagnostic.message.contains(&format!("fun {classifier}.")),
            "{diagnostic:?}"
        );
    }
    assert_eq!(common::compiler_errors(&outcome.krusty_stderr), diagnostics);
}

/// A nullable function-typed parameter is no subtype of a type variable bounded by `Any`, so an
/// overload taking `((O) -> Unit)?` is not more specific than one taking `E : Any` there, and the
/// call stays ambiguous as kotlinc reports it.
#[test]
fn a_nullable_function_parameter_is_not_more_specific_than_a_bounded_type_variable() {
    let source = r#"
interface Flow<T>
interface MutableSharedFlow<T> : Flow<T>

fun use(output: ((Out) -> Unit)) {
    val p = present(output) { Handler() }
}

abstract class Presenter<Events, Model, Output> {
    abstract fun render(events: Events): Model
}

fun <Event : Any, Model, Output> present(
    events: Event,
    output: ((Output) -> Unit)? = null,
    provider: () -> Presenter<Event, Model, Output>,
): Model = null!!

fun <Event : Any, Model, Output> present(
    output: ((Output) -> Unit)? = null,
    capacity: Int = 16,
    provider: () -> Presenter<Flow<Event>, Model, Output>,
): Pair<Model, MutableSharedFlow<Event>> = null!!

private class Handler : Presenter<Flow<In>, Mod, Out>() {
    override fun render(events: Flow<In>): Mod = Mod()
}

class In
class Out
class Mod
"#;
    let outcome = common::compiler_diagnostics(&[("NullableFunction.kt", source)], &[]);
    assert_eq!(outcome.reference_code, 1, "{}", outcome.reference_stderr);
    assert_eq!(outcome.krusty_code, 1, "{}", outcome.krusty_stderr);
    let diagnostics = common::compiler_errors(&outcome.reference_stderr);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(
        diagnostics[0]
            .message
            .starts_with("overload resolution ambiguity"),
        "{diagnostics:?}"
    );
    assert_eq!(common::compiler_errors(&outcome.krusty_stderr), diagnostics);
}

/// An extension on a narrower generic receiver (`B<T> : A<T>`) with a non-null lambda input `(T)`
/// must not beat the base extension with a nullable lambda input `(T?)`: the receiver and the
/// contravariant parameter constrain specificity in opposite directions, so the call stays
/// ambiguous as kotlinc reports it.
#[test]
fn an_extension_receiver_narrowing_does_not_beat_an_opposing_nullable_function_input() {
    let source = r#"
open class A<T>(val value: T)
class B<T>(value: T) : A<T>(value)

fun <T> A<T>.foo(block: (T?) -> Unit) {}
fun <T> B<T>.foo(block: (T) -> Unit) {}

fun main() {
    B("string").foo {}
}
"#;
    let outcome = common::compiler_diagnostics(&[("OpposingNullableFunction.kt", source)], &[]);
    assert_eq!(outcome.reference_code, 1, "{}", outcome.reference_stderr);
    assert_eq!(outcome.krusty_code, 1, "{}", outcome.krusty_stderr);
    let diagnostics = common::compiler_errors(&outcome.reference_stderr);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(
        diagnostics[0]
            .message
            .starts_with("overload resolution ambiguity"),
        "{diagnostics:?}"
    );
    assert_eq!(common::compiler_errors(&outcome.krusty_stderr), diagnostics);
}
