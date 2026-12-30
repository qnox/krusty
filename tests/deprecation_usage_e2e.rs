//! kotlinc's deprecation checks for this compilation's own declarations
//! (`FirDeprecationChecker`, `FirDeprecatedQualifierChecker`, `FirDeprecatedTypeChecker`): a use of
//! a declaration annotated `@Deprecated` reports `'<symbol>' is deprecated.<message>` at the used
//! name. `WARNING` is a warning, `ERROR` and `HIDDEN` are errors, and a `HIDDEN` callable is not a
//! candidate at all.

use super::common;

/// Compile `source` with both compilers and require the same complete errors and warnings, which
/// must also be `errors` and `warnings` (`line:column: message`, in emission order).
fn assert_matches_kotlinc(source: &str, errors: &[&str], warnings: &[&str]) {
    assert_matches_kotlinc_with_args(source, &[], errors, warnings);
}

/// Compile named sources and require the same complete errors and warnings, including each
/// diagnostic's file. `errors` and `warnings` are `file:line:column: message` in emission order,
/// so their length is the diagnostic count.
fn assert_sources_match_kotlinc(sources: &[(&str, &str)], errors: &[&str], warnings: &[&str]) {
    let result =
        common::compiler_diagnostics_with_shared_args(sources, &[common::stdlib_jar()], &[]);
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
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let krusty_warnings = render(&common::compiler_warnings(&krusty_output));
    let kotlinc_warnings = render(&common::compiler_warnings(&result.reference_stderr));
    assert_eq!(kotlinc_errors, errors, "kotlinc errors");
    assert_eq!(kotlinc_warnings, warnings, "kotlinc warnings");
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
    assert_eq!(krusty_errors.len(), errors.len());
}

/// [`assert_matches_kotlinc`] with `arguments` passed to both compilers.
fn assert_matches_kotlinc_with_args(
    source: &str,
    arguments: &[String],
    errors: &[&str],
    warnings: &[&str],
) {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Deprecations.kt", source)],
        &[common::stdlib_jar()],
        arguments,
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |diagnostics: &[common::CompilerError]| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}: {}",
                    diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    let krusty_errors = render(&common::compiler_errors(&krusty_output));
    let kotlinc_errors = render(&common::compiler_errors(&result.reference_stderr));
    let krusty_warnings = render(&common::compiler_warnings(&krusty_output));
    let kotlinc_warnings = render(&common::compiler_warnings(&result.reference_stderr));
    assert_eq!(kotlinc_errors, errors, "kotlinc errors");
    assert_eq!(kotlinc_warnings, warnings, "kotlinc warnings");
    assert_eq!(krusty_errors, kotlinc_errors, "errors\n{krusty_output}");
    assert_eq!(
        krusty_warnings, kotlinc_warnings,
        "warnings\n{krusty_output}"
    );
    assert_eq!(result.krusty_code == 0, result.reference_code == 0);
}

#[test]
fn warning_level_uses_report_at_the_used_name() {
    assert_matches_kotlinc(
        r#"@Deprecated("Use g instead")
fun f(x: Int): Int = x

@Deprecated("")
fun blank() {}

@Deprecated("ends with a dot.")
fun dotted() {}

@Deprecated("  padded  ")
fun padded() {}

@Deprecated("ext")
fun String.ext(): Int = length

@Deprecated("top")
var counter = 0

@Deprecated("class")
open class Old(val v: Int) {
    class Nested
    fun member() {}
}

@Deprecated("iface")
interface OldApi

@Deprecated("obj")
object Registry {
    fun lookup() = 1
}

class Holder {
    @Deprecated("member fun") fun m() {}
    @Deprecated("member val") val p: Int = 1
    var s: Int = 0
        @Deprecated("setter") set
    val g: Int
        @Deprecated("getter") get() = 2
}

class Ctor @Deprecated("primary") constructor(val a: Int)
class Secondary { @Deprecated("secondary") constructor() }


class Sub : Old(1), OldApi

fun use(h: Holder, o: Old, any: Any): List<Old> {
    f(1)
    blank()
    dotted()
    padded()
    "s".ext()
    counter = 1
    counter
    h.m()
    h.p
    h.s = 2
    h.s
    h.g
    val ref = ::f
    val local: Old? = null
    Old(1)
    Old.Nested()
    o.member()
    Registry.lookup()
    Ctor(1)
    Secondary()
    any is OldApi
    any as? Old
    val literal = Old::class
    return listOf<Old>()
}

@Deprecated("deprecated user")
fun deprecatedUser() = f(2)

@Suppress("DEPRECATION")
fun suppressed() = f(3)
"#,
        &[],
        &[
            "46:13: 'class Old : Any' is deprecated. class.",
            "46:21: 'interface OldApi : Any' is deprecated. iface.",
            "48:23: 'class Old : Any' is deprecated. class.",
            "48:44: 'class Old : Any' is deprecated. class.",
            "49:5: 'fun f(x: Int): Int' is deprecated. Use g instead.",
            "50:5: 'fun blank(): Unit' is deprecated.",
            "51:5: 'fun dotted(): Unit' is deprecated. ends with a dot.",
            "52:5: 'fun padded(): Unit' is deprecated. padded.",
            "53:9: 'fun String.ext(): Int' is deprecated. ext.",
            "54:5: 'var counter: Int' is deprecated. top.",
            "55:5: 'var counter: Int' is deprecated. top.",
            "56:7: 'fun m(): Unit' is deprecated. member fun.",
            "57:7: 'val p: Int' is deprecated. member val.",
            "58:7: 'var s: Int' is deprecated. setter.",
            "60:7: 'val g: Int' is deprecated. getter.",
            "61:17: 'fun f(x: Int): Int' is deprecated. Use g instead.",
            "62:16: 'class Old : Any' is deprecated. class.",
            "63:5: 'constructor(v: Int): Old' is deprecated. class.",
            "64:5: 'class Old : Any' is deprecated. class.",
            "66:5: 'object Registry : Any' is deprecated. obj.",
            "67:5: 'constructor(a: Int): Ctor' is deprecated. primary.",
            "68:5: 'constructor(): Secondary' is deprecated. secondary.",
            "69:12: 'interface OldApi : Any' is deprecated. iface.",
            "70:13: 'class Old : Any' is deprecated. class.",
            "71:19: 'class Old : Any' is deprecated. class.",
            "72:19: 'class Old : Any' is deprecated. class.",
            "76:24: 'fun f(x: Int): Int' is deprecated. Use g instead.",
        ],
    );
}

/// A source warning retains its diagnostic identity through the frontend so the CLI can apply
/// kotlinc's named policy independently of global `-Werror` and `-nowarn`.
#[test]
fn named_warning_policy_controls_deprecation() {
    const SOURCE: &str = "@Deprecated(\"old\")\n\
                          fun old() {}\n\
                          fun use() {\n\
                          \x20   old()\n\
                          }\n";
    struct Case {
        level: &'static str,
        arguments: &'static [&'static str],
        code: i32,
        errors: &'static [&'static str],
        warnings: &'static [&'static str],
    }
    let cases = [
        Case {
            level: "disabled",
            arguments: &["-Xwarning-level=DEPRECATION:disabled"],
            code: 0,
            errors: &[],
            warnings: &[],
        },
        Case {
            level: "error",
            arguments: &["-Xwarning-level=DEPRECATION:error"],
            code: 1,
            errors: &["4:5: 'fun old(): Unit' is deprecated. old."],
            warnings: &[],
        },
        Case {
            level: "warning-over-werror",
            arguments: &["-Werror", "-Xwarning-level=DEPRECATION:warning"],
            code: 0,
            errors: &[],
            warnings: &["4:5: 'fun old(): Unit' is deprecated. old."],
        },
        Case {
            level: "warning-over-nowarn",
            arguments: &["-nowarn", "-Xwarning-level=DEPRECATION:warning"],
            code: 0,
            errors: &[],
            warnings: &["4:5: 'fun old(): Unit' is deprecated. old."],
        },
    ];
    let render = |diagnostics: &[common::CompilerError]| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}: {}",
                    diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };

    for case in cases {
        let arguments = case
            .arguments
            .iter()
            .map(|argument| (*argument).to_string())
            .collect::<Vec<_>>();
        let result = common::compiler_diagnostics_with_shared_args(
            &[("DeprecationPolicy.kt", SOURCE)],
            &[common::stdlib_jar()],
            &arguments,
        );
        let krusty_errors = render(&common::compiler_errors(&result.krusty_stderr));
        let reference_errors = render(&common::compiler_errors(&result.reference_stderr));
        let krusty_warnings = render(&common::compiler_warnings(&result.krusty_stderr));
        let reference_warnings = render(&common::compiler_warnings(&result.reference_stderr));

        assert_eq!(result.reference_code, case.code, "{} reference", case.level);
        assert_eq!(result.krusty_code, case.code, "{} krusty", case.level);
        assert_eq!(reference_errors, case.errors, "{} reference", case.level);
        assert_eq!(krusty_errors, reference_errors, "{} errors", case.level);
        assert_eq!(
            reference_warnings, case.warnings,
            "{} reference",
            case.level
        );
        assert_eq!(
            krusty_warnings, reference_warnings,
            "{} warnings",
            case.level
        );
        assert_eq!(
            result.krusty_stdout.is_empty(),
            case.code != 0,
            "{} stdout",
            case.level
        );
    }
}

/// `DeprecationLevel.ERROR` reports at the same positions, as errors.
#[test]
fn error_level_uses_are_errors() {
    assert_matches_kotlinc(
        r#"@Deprecated("err", level = DeprecationLevel.ERROR)
fun f(x: Int): Int = x

@Deprecated("err prop", level = DeprecationLevel.ERROR)
val p = 1

@Deprecated("err class", level = DeprecationLevel.ERROR)
open class EC

@Deprecated("err iface", level = DeprecationLevel.ERROR)
interface EI

class Sub : EC(), EI

class Members {
    @Deprecated("err member", level = DeprecationLevel.ERROR)
    fun m() {}
}

fun use(x: Any, members: Members) {
    f(1)
    p
    members.m()
    EC()
    x is EC
    x as? EI
    val k = EC::class
    val r = ::f
}
"#,
        &[
            "13:13: 'class EC : Any' is deprecated. err class.",
            "13:19: 'interface EI : Any' is deprecated. err iface.",
            "21:5: 'fun f(x: Int): Int' is deprecated. err.",
            "22:5: 'val p: Int' is deprecated. err prop.",
            "23:13: 'fun m(): Unit' is deprecated. err member.",
            "24:5: 'constructor(): EC' is deprecated. err class.",
            "25:10: 'class EC : Any' is deprecated. err class.",
            "26:11: 'interface EI : Any' is deprecated. err iface.",
            "27:13: 'class EC : Any' is deprecated. err class.",
            "28:15: 'fun f(x: Int): Int' is deprecated. err.",
        ],
        &[],
    );
}

/// A `HIDDEN` callable is no candidate: a call selects a visible overload or is unresolved. A
/// `HIDDEN` classifier still resolves, and every use of it is an error.
#[test]
fn hidden_level_removes_callables_but_not_classifiers() {
    assert_matches_kotlinc(
        r#"@Deprecated("hidden fun", level = DeprecationLevel.HIDDEN)
fun h(): Int = 1

fun h(x: Int): Int = x

@Deprecated("hidden prop", level = DeprecationLevel.HIDDEN)
val hp = 1

@Deprecated("hidden class", level = DeprecationLevel.HIDDEN)
class HC

class Members {
    @Deprecated("hidden member", level = DeprecationLevel.HIDDEN)
    fun m() {}
    @Deprecated("hidden member prop", level = DeprecationLevel.HIDDEN)
    val q = 1
}

fun use(members: Members) {
    h()
    h(1)
    hp
    HC()
    val c: HC? = null
    members.m()
    members.q
}
"#,
        &[
            "20:5: no value passed for parameter 'x'.",
            "22:5: unresolved reference 'hp'.",
            "23:5: 'constructor(): HC' is deprecated. hidden class.",
            "24:12: 'class HC : Any' is deprecated. hidden class.",
            "25:13: unresolved reference 'm'.",
            "26:13: unresolved reference 'q'.",
        ],
        &[],
    );
}

/// A `HIDDEN` extension and its same-signature replacement are one imported candidate. The call
/// site is another package, which is how a dependency module's replacement is used.
#[test]
fn hidden_same_signature_replacement_imported_from_another_package_is_the_only_candidate() {
    let hidden = r#"package app

interface ModalityState

@Deprecated("Moved", level = DeprecationLevel.HIDDEN)
fun ModalityState.asContextElement(): Int = 1
"#;
    let visible = r#"package app

fun ModalityState.asContextElement(): Int = 2
"#;
    let call = r#"package use

import app.ModalityState
import app.asContextElement

fun use(state: ModalityState): Int = state.asContextElement()
"#;
    assert_sources_match_kotlinc(
        &[
            ("Hidden.kt", hidden),
            ("Visible.kt", visible),
            ("Call.kt", call),
        ],
        &[],
        &[],
    );
    let checked = inferred_dependency_diagnostics(call, &[hidden, visible]);
    assert_eq!(
        checked.len(),
        0,
        "checked-file diagnostic count\n{checked:?}"
    );
    assert_eq!(checked, Vec::<String>::new(), "checked-file diagnostics");
}

/// The receiver is a Java class, as `ModalityState` is. The hidden Kotlin extension is still not
/// a call candidate beside its replacement.
#[test]
fn hidden_same_signature_extension_on_a_java_class_is_not_a_candidate() {
    assert_sources_match_kotlinc(
        &[
            (
                "ModalityState.java",
                "package app;\npublic abstract class ModalityState {}\n",
            ),
            (
                "Hidden.kt",
                r#"package app

@Deprecated("Moved", level = DeprecationLevel.HIDDEN)
fun ModalityState.asContextElement(): Int = 1
"#,
            ),
            (
                "Visible.kt",
                r#"package app

fun ModalityState.asContextElement(): Int = 2
"#,
            ),
            (
                "Call.kt",
                r#"package use

import app.ModalityState
import app.asContextElement

fun use(state: ModalityState): Int = state.asContextElement()
"#,
            ),
        ],
        &[],
        &[],
    );
}

/// A sibling signature that cannot finalize must not keep a `DeprecationLevel.HIDDEN` overload
/// in candidate collection. kotlinc reports the unresolved type and selects the visible overload.
#[test]
fn hidden_overload_stays_hidden_when_a_sibling_signature_fails() {
    let sources = [
        ("Host.kt", "package app\ninterface Host\n"),
        (
            "Hidden.kt",
            r#"package app

@Deprecated("Moved", level = DeprecationLevel.HIDDEN)
fun Host.moved(): Int = 1
"#,
        ),
        (
            "Visible.kt",
            r#"package app

fun Host.moved(): Int = 2

@Deprecated("nope")
fun broken(value: Missing): Int = 0
"#,
        ),
        (
            "Call.kt",
            r#"package use

import app.Host
import app.moved

fun use(host: Host) {
    host.moved()
}
"#,
        ),
    ];
    let result =
        common::compiler_diagnostics_with_shared_args(&sources, &[common::stdlib_jar()], &[]);
    let krusty = common::rendered_error_blocks(&result.krusty_stderr, true);
    let kotlinc = common::rendered_error_blocks(&result.reference_stderr, true);
    assert!(
        !kotlinc.is_empty(),
        "kotlinc reported no error\n{}",
        result.reference_stderr
    );
    assert_eq!(
        krusty.len(),
        kotlinc.len(),
        "diagnostic count\nkrusty={krusty:#?}\nkotlinc={kotlinc:#?}\n{}",
        result.krusty_stderr
    );
    assert_eq!(krusty, kotlinc, "complete diagnostics");
}

/// Diagnostics of `checked` when `support` files are inferred dependency sources.
fn inferred_dependency_diagnostics(checked: &str, support: &[&str]) -> Vec<String> {
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(vec![
        common::stdlib_jar(),
        common::jdk_modules(),
    ]));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
            .expect("JVM provider initialization"),
    );
    let mut inputs = vec![krusty::frontend::SourceInput::kotlin(checked)];
    inputs.extend(
        support
            .iter()
            .copied()
            .map(krusty::frontend::SourceInput::kotlin),
    );
    let mut diagnostics = krusty::diag::DiagSink::new();
    let _ = krusty::frontend::analyze_source_set_prefix_in_trimmed(
        &inputs,
        1,
        inputs.len(),
        krusty::frontend::PlatformProvider::jvm(platform),
        &krusty::features::Session::from(krusty::features::LangFeatures::from_environment()),
        &mut diagnostics,
    );
    diagnostics
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.file == 0)
        .map(|diagnostic| {
            diagnostic
                .message(krusty::diag::DiagnosticNames::Hidden)
                .into_owned()
        })
        .collect()
}

/// The selected accessor is the used declaration for deprecation purposes. Its annotation wins
/// over the property's annotation instead of merely filling in a missing property annotation.
#[test]
fn selected_accessor_deprecation_overrides_the_property() {
    assert_matches_kotlinc(
        r#"class Accessors {
    @Deprecated("property warning")
    val selected: Int
        @Deprecated("getter error", level = DeprecationLevel.ERROR) get() = 1
}

fun use(a: Accessors) {
    println(a.selected)
}
"#,
        &["8:15: 'val selected: Int' is deprecated. getter error."],
        &[],
    );
}

/// Kotlin's diagnostic name for both `ERROR` and the applicable classifier form of `HIDDEN` is
/// `DEPRECATION_ERROR`; one suppression therefore covers both exact semantic levels.
#[test]
fn deprecation_error_suppression_covers_error_and_hidden() {
    assert_matches_kotlinc(
        r#"@Deprecated("error", level = DeprecationLevel.ERROR)
fun error() {}

@Deprecated("hidden", level = DeprecationLevel.HIDDEN)
class Hidden

@Suppress("DEPRECATION_ERROR")
fun use(): Hidden? {
    error()
    return null
}
"#,
        &[],
        &[],
    );
}

/// A `@Suppress` on a parameter of any kind covers the whole parameter: its type reference and
/// its default value. The unsuppressed parameters are the controls.
#[test]
fn parameter_suppression_covers_its_type_and_default() {
    assert_matches_kotlinc(
        r#"@Deprecated("old")
class Old

annotation class Ann(
    @Suppress("DEPRECATION") val suppressed: kotlin.reflect.KClass<out Old> = Old::class,
    val control: kotlin.reflect.KClass<out Old>,
)

class Ctor(
    @Suppress("DEPRECATION") val suppressed: Old? = Old(),
    val control: Old?,
    @Suppress("DEPRECATION") plain: Old? = Old(),
    plainControl: Old?,
) {
    constructor(@Suppress("DEPRECATION") secondary: Old? = Old()) : this(null, null, secondary, null)
}

fun function(
    @Suppress("DEPRECATION") suppressed: Old? = Old(),
    control: Old?,
) {
    fun local(@Suppress("DEPRECATION") suppressed: Old? = Old(), control: Old?) {}
}

interface Bodyless {
    fun member(@Suppress("DEPRECATION") suppressed: Old?, control: Old?)
}
"#,
        &[],
        &[
            "6:44: 'class Old : Any' is deprecated. old.",
            "11:18: 'class Old : Any' is deprecated. old.",
            "13:19: 'class Old : Any' is deprecated. old.",
            "20:14: 'class Old : Any' is deprecated. old.",
            "22:75: 'class Old : Any' is deprecated. old.",
            "26:68: 'class Old : Any' is deprecated. old.",
        ],
    );
}

/// kotlin-script-runtime's `ScriptTemplateAdditionalCompilerArguments` shape: an annotation
/// parameter whose `@Suppress` covers the deprecated class in its type and default compiles
/// cleanly under `-Werror`.
#[test]
fn suppressed_annotation_parameter_compiles_under_werror() {
    assert_matches_kotlinc_with_args(
        r#"import kotlin.reflect.KClass

@Deprecated("old")
interface Provider

annotation class Arguments(
    val arguments: Array<String> = [],
    @Suppress("DEPRECATION") val provider: KClass<out Provider> = Provider::class
)
"#,
        &["-Werror".to_string()],
        &[],
        &[],
    );
}

/// A deprecated use inside a parameter's default value is reported once, wherever the default is
/// declared, as kotlinc does.
#[test]
fn deprecated_use_in_a_default_value_is_reported_once() {
    assert_matches_kotlinc(
        r#"@Deprecated("old")
class Old

fun top(value: Any? = Old()) {}

class Holder(val primary: Any? = Old()) {
    constructor(secondary: Int, value: Any? = Old()) : this()

    fun member(value: Any? = Old()) {}
}

fun outer() {
    fun local(value: Any? = Old()) {}
}
"#,
        &[],
        &[
            "4:23: 'constructor(): Old' is deprecated. old.",
            "6:34: 'constructor(): Old' is deprecated. old.",
            "7:47: 'constructor(): Old' is deprecated. old.",
            "9:30: 'constructor(): Old' is deprecated. old.",
            "13:29: 'constructor(): Old' is deprecated. old.",
        ],
    );
}

#[test]
fn hidden_constructor_is_not_a_candidate() {
    assert_matches_kotlinc(
        r#"class HiddenConstructor @Deprecated("hidden constructor", level = DeprecationLevel.HIDDEN) constructor()

fun use() {
    HiddenConstructor()
}
"#,
        &["4:5: unresolved reference 'HiddenConstructor'."],
        &[],
    );
}

/// Getter and setter candidate availability is independent: the opposite accessor on the same
/// property remains usable when one accessor is `HIDDEN`.
#[test]
fn hidden_accessors_are_removed_independently() {
    assert_matches_kotlinc(
        r#"class Accessors {
    var hiddenGet: Int = 0
        @Deprecated("hidden getter", level = DeprecationLevel.HIDDEN) get

    var hiddenSet: Int = 0
        @Deprecated("hidden setter", level = DeprecationLevel.HIDDEN) set
}

fun use(a: Accessors) {
    println(a.hiddenGet)
    a.hiddenGet = 1
    println(a.hiddenSet)
    a.hiddenSet = 1
}
"#,
        &[
            "10:15: unresolved reference 'hiddenGet'.",
            "13:7: unresolved reference 'hiddenSet'.",
        ],
        &[],
    );
}

/// A bare assignment selected through an implicit receiver retains the same stable extension
/// declaration identity as an explicit receiver write.
#[test]
fn implicit_extension_property_write_reports_deprecation() {
    assert_matches_kotlinc(
        r#"class Receiver

@Deprecated("extension error", level = DeprecationLevel.ERROR)
var Receiver.extension: Int
    get() = 0
    set(_) {}

fun use(receiver: Receiver) {
    with(receiver) {
        extension = 1
    }
}
"#,
        &["10:9: 'var Receiver.extension: Int' is deprecated. extension error."],
        &[],
    );
}

/// The deprecated declaration renders in short form, without visibility, `inline`, `infix`,
/// `const`, `lateinit` or class modifiers.
#[test]
fn symbols_render_as_kotlinc_declarations() {
    assert_matches_kotlinc(
        r#"@Deprecated("g1")
fun <T : Comparable<T>> g1(x: T, vararg ys: String, z: Int = 0, f: (Int) -> String? = { null }): List<T>? = null

@Deprecated("g2")
inline fun <reified T> g2(noinline f: suspend () -> Unit, crossinline h: () -> Unit) {}

@Deprecated("g3")
suspend fun g3() {}

@Deprecated("g5")
val <T> List<T>.g5: Int get() = size

@Deprecated("g6")
const val g6 = 1

@Deprecated("g7")
lateinit var g7: String

@Deprecated("g8")
infix fun Int.g8(other: Int): Int = this + other

class G10<T, out R> @Deprecated("g10") constructor(x: T)

class O {
    inner class In @Deprecated("in") constructor()
}

@Deprecated("g11")
enum class G11 { A }

@Deprecated("g13")
annotation class G13

@Deprecated("g14")
data class G14(val x: Int)

@Deprecated("g16")
fun interface G16 { fun run() }

interface I
class WithCompanion {
    @Deprecated("comp")
    companion object : I {
        fun make() = 1
    }
}

@Deprecated("g18")
sealed class G18

@Deprecated("g19")
class G19<in T, out R : Any>

suspend fun use(o: O) {
    g1(1)
    g2<Int>({}, {})
    g3()
    listOf(1).g5
    g6
    g7 = ""
    1 g8 2
    G10<Int, String>(1)
    o.In()
    val a: G11? = null
    val b: G13? = null
    G14(1)
    val c: G16? = null
    WithCompanion.make()
    val d: G18? = null
    val e: G19<Int, String>? = null
}
"#,
        &[],
        &[
            "55:5: 'fun <T : Comparable<T>> g1(x: T, vararg ys: String, z: Int = ..., f: (Int) -> String? = ...): List<T>?' is deprecated. g1.",
            "56:5: 'fun <reified T> g2(noinline f: suspend () -> Unit, crossinline h: () -> Unit): Unit' is deprecated. g2.",
            "57:5: 'suspend fun g3(): Unit' is deprecated. g3.",
            "58:15: 'val <T> List<T>.g5: Int' is deprecated. g5.",
            "59:5: 'val g6: Int' is deprecated. g6.",
            "60:5: 'var g7: String' is deprecated. g7.",
            "61:7: 'fun Int.g8(other: Int): Int' is deprecated. g8.",
            "62:5: 'constructor<T, out R>(x: T): G10<T, R>' is deprecated. g10.",
            "63:7: 'O.constructor(): O.In' is deprecated. in.",
            "64:12: 'enum class G11 : Enum<G11>' is deprecated. g11.",
            "65:12: 'annotation class G13 : Annotation' is deprecated. g13.",
            "66:5: 'constructor(x: Int): G14' is deprecated. g14.",
            "67:12: 'fun interface G16 : Any' is deprecated. g16.",
            "68:5: 'companion object Companion : I' is deprecated. comp.",
            "69:12: 'class G18 : Any' is deprecated. g18.",
            "70:12: 'class G19<in T, out R : Any> : Any' is deprecated. g19.",
        ],
    );
}

const EXPECTATIONS: &str = r#"expect fun warn(): String
expect fun error(): String
expect fun hidden(): String
expect val property: String

expect class Box() {
    fun value(): String
}

fun common(): String {
    if (warn() != "OK") return "Warn fail"
    if (error() != "OK") return "Error fail"
    if (hidden() != "OK") return "Hidden fail"
    return property + Box().value()
}
"#;

const ACTUALS: &str = r#"@Deprecated("", level = DeprecationLevel.WARNING)
actual fun warn(): String = "OK"

@Deprecated("", level = DeprecationLevel.ERROR)
actual fun error(): String = "OK"

@Deprecated("", level = DeprecationLevel.HIDDEN)
actual fun hidden(): String = "OK"

@Deprecated("prop")
actual val property: String = "OK"

actual class Box actual constructor() {
    @Deprecated("value")
    actual fun value(): String = "OK"
}

fun platform(): String = warn() + property + Box().value()
"#;

/// A common source's reference binds to the `expect` header, which is not deprecated, so a
/// deprecated `actual` (even a `HIDDEN` one) reports only where platform code uses it, named with
/// its `actual` modifier.
#[test]
fn a_common_use_of_a_deprecated_actual_reports_nothing() {
    let sources = [("common.kt", EXPECTATIONS), ("lib.kt", ACTUALS)];
    let dir = common::scratch_dir().expect("scratch directory");
    let paths = sources
        .iter()
        .map(|(name, source)| {
            let path = dir.join(name);
            std::fs::write(&path, source).expect("write source");
            path.to_string_lossy().into_owned()
        })
        .collect::<Vec<_>>();
    let mut arguments = vec![
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", paths[0]),
        "-d".to_string(),
        dir.join("out").to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
    ];
    arguments.extend(paths);
    let (status, reference) =
        common::kotlinc_compile(&arguments).expect("reference kotlinc available");
    let _ = std::fs::remove_dir_all(&dir);
    let render = |severity: &str, diagnostics: Vec<common::CompilerError>| {
        diagnostics
            .into_iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {severity}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    let mut kotlinc = render("error", common::compiler_errors(&reference));
    kotlinc.extend(render("warning", common::compiler_warnings(&reference)));
    let expected = [
        "lib.kt:18:26: warning: 'actual fun warn(): String' is deprecated.",
        "lib.kt:18:35: warning: 'actual val property: String' is deprecated. prop.",
        "lib.kt:18:52: warning: 'actual fun value(): String' is deprecated. value.",
    ];
    assert_eq!(status, 0, "kotlinc accepts the source set\n{reference}");
    assert_eq!(kotlinc, expected, "kotlinc diagnostics");
    assert_eq!(
        common::source_set_compile::source_set_diagnostics(&sources, 1),
        expected,
        "krusty diagnostics"
    );
}

#[test]
fn a_typealias_reports_the_deprecated_classes_its_right_hand_side_names() {
    assert_matches_kotlinc(
        r#"@Deprecated("", level = DeprecationLevel.HIDDEN)
object Impl
@Deprecated("gone", level = DeprecationLevel.ERROR)
class E
class Box<T>

typealias A = Impl
typealias B = E
typealias F = Box<E>
typealias I = E?

class C {
    typealias J = E
}

@Suppress("DEPRECATION_ERROR")
typealias L = E
"#,
        &[
            "7:15: 'object Impl : Any' is deprecated.",
            "8:15: 'class E : Any' is deprecated. gone.",
            "9:19: 'class E : Any' is deprecated. gone.",
            "10:15: 'class E : Any' is deprecated. gone.",
            "13:19: 'class E : Any' is deprecated. gone.",
        ],
        &[],
    );
}

#[test]
fn a_typealias_of_a_warning_level_class_warns() {
    assert_matches_kotlinc(
        r#"@Deprecated("old")
class W
class Box<T>

typealias D = W

class C {
    typealias K = Box<W>
}
"#,
        &[],
        &[
            "5:15: 'class W : Any' is deprecated. old.",
            "8:23: 'class W : Any' is deprecated. old.",
        ],
    );
}
