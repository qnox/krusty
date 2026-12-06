//! The unused return value warning (`-Xreturn-value-checker`), compared with kotlinc: every word it
//! reports, its position, and its exit status.
//!
//! A discarded call or property read warns when the declaration it selects must be used: a
//! declaration marked `@MustUseReturnValues` or enclosed by a class, an object, a property or a
//! file that is, a standard library declaration that records so, and in `full` mode every
//! declaration but an `@IgnorableReturnValue` one.

use std::path::{Path, PathBuf};

use super::common;

/// The release under test, whose kotlinc each case is compared with.
fn release() -> String {
    krusty::kotlin_version::environment_release().to_string()
}

/// Whether the release under test has made the checker stable. A release before that has no
/// `default` mode, and its checker is off unless the command line names a mode.
fn checker_is_stable() -> bool {
    !krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    )
    .has(krusty::kotlin_version::Quirk::ReturnValueCheckerHasNoDefaultMode)
}

/// `arguments` with the checker on: a case that names no mode runs under the stable checker's
/// default, which is `check`, and a release that has not made the checker stable is given that
/// mode explicitly.
fn checking<'a>(arguments: &[&'a str]) -> Vec<&'a str> {
    let mut checking = arguments.to_vec();
    if !checker_is_stable()
        && !arguments
            .iter()
            .any(|argument| argument.starts_with("-Xreturn-value-checker="))
    {
        checking.push("-Xreturn-value-checker=check");
    }
    checking
}

/// Compile `source` with both compilers under `arguments`; both must exit alike and report the same
/// diagnostics.
fn assert_like_kotlinc(source: &str, arguments: &[&str]) {
    assert_with_dependency_like_kotlinc(source, arguments, None);
}

fn assert_with_dependency_like_kotlinc(source: &str, arguments: &[&str], dependency: Option<&str>) {
    let arguments = checking(arguments);
    let arguments = arguments.as_slice();
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let path = |name: &str| -> PathBuf { work.join(name) };
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let dependency = dependency.map(|dependency| {
        std::fs::write(path("Api.kt"), dependency).expect("write the dependency source");
        let jar = text(&path("dependency.jar"));
        let (code, stderr) = common::kotlinc_server::kotlinc_compile_for_release(
            &release(),
            &[
                text(&path("Api.kt")),
                "-Xreturn-value-checker=check".into(),
                "-d".into(),
                jar.clone(),
            ],
        )
        .expect("the reference kotlinc is available");
        assert_eq!(code, 0, "kotlinc compiles the dependency: {stderr}");
        jar
    });
    std::fs::write(path("Source.kt"), source).expect("write the source");
    let command_line = |output: &str| {
        let mut command_line = vec![text(&path("Source.kt")), "-d".into(), text(&path(output))];
        command_line.extend(arguments.iter().map(|argument| argument.to_string()));
        if let Some(dependency) = &dependency {
            command_line.extend(["-classpath".to_string(), dependency.clone()]);
        }
        command_line
    };
    let (kotlinc_code, kotlinc_stderr) =
        common::kotlinc_server::kotlinc_compile_for_release(&release(), &command_line("kotlinc"))
            .expect("the reference kotlinc is available");
    if !arguments.contains(&"-Xreturn-value-checker=disable") {
        let warnings = common::compiler_warnings(&kotlinc_stderr);
        assert!(
            !warnings.is_empty(),
            "the case must make kotlinc emit a source warning:\n{kotlinc_stderr}"
        );
    }
    let krusty = std::process::Command::new(common::krusty_binary())
        .arg(format!("-Xkotlin-reference-version={}", release()))
        .args(command_line("krusty"))
        .output()
        .expect("run krusty");
    common::assert_same_cli_diagnostic_stream(
        &krusty,
        kotlinc_code,
        &kotlinc_stderr,
        &work,
        arguments,
    );
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn unused_results_follow_metadata_contracts() {
    if !checker_is_stable() {
        return;
    }
    assert_with_dependency_like_kotlinc(
        "\
@file:MustUseReturnValues
import example.*

fun required(): Int = 7
fun nullable(): String? = \"x\"
@IgnorableReturnValue fun optional(): Int = 8

fun cases(branch: Boolean, unknown: () -> Int) {
    required()
    forward { required() }
    forward { optional() }
    keep(required())
    keep(optional())
    required().apply {}
    optional().apply {}
    nullable()?.apply {}
    choose(branch, { required() }, unknown)
    choose(branch, unknown, { required() })
    choose(branch, { optional() }, { required() })
    choose(branch, { optional() }, { optional() })
    run { branch && error(\"abort\") }
}
",
        &[],
        Some(
            "\
@file:MustUseReturnValues
package example
import kotlin.contracts.*

@OptIn(ExperimentalContracts::class)
inline fun <R> forward(action: () -> R): R {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE); returnsResultOf(action) }
    return action()
}

@OptIn(ExperimentalContracts::class)
fun <R> keep(value: R): R {
    contract { returnsParameter(value) }
    return value
}

@OptIn(ExperimentalContracts::class)
inline fun <R> choose(branch: Boolean, left: () -> R, right: () -> R): R {
    contract { returnsResultOf(left); returnsResultOf(right) }
    return if (branch) left() else right()
}
",
        ),
    );
}

#[test]
fn a_dependency_keeps_the_return_value_policy_of_its_declaring_file() {
    assert_with_dependency_like_kotlinc(
        "import example.ignored
import example.required
fun useLibrary() {
    required()
    ignored()
}",
        &[],
        Some(
            "@file:MustUseReturnValues
package example
fun required(): String = \"value\"
@IgnorableReturnValue
fun ignored(): String = \"value\"
",
        ),
    );
}

const SCOPES: &str = "\
fun plain(): String = \"\"

@MustUseReturnValues
object Scoped {
    fun member(): String = \"\"

    @IgnorableReturnValue
    fun quiet(): String = \"\"

    val property: String = \"\"

    class Nested {
        fun deep(): String = \"\"
    }
}

@MustUseReturnValues
class Holder {
    fun member(): String = \"\"
    val property: String get() = \"\"
}

class Unmarked {
    fun other(): String = \"\"
}

fun test(holder: Holder, unmarked: Unmarked) {
    plain()
    Scoped.member()
    Scoped.quiet()
    Scoped.property
    Scoped.Nested().deep()
    holder.member()
    holder.property
    unmarked.other()
}
";

#[test]
fn a_marked_declaration_or_scope_makes_a_discarded_result_a_warning() {
    assert_like_kotlinc(SCOPES, &[]);
}

#[test]
fn the_check_mode_is_the_default_of_the_stable_release() {
    assert_like_kotlinc(SCOPES, &["-Xreturn-value-checker=check"]);
    // A release that has not made the checker stable refuses `default`, which
    // `return_value_checker_arguments_e2e` pins.
    if checker_is_stable() {
        assert_like_kotlinc(SCOPES, &["-Xreturn-value-checker=default"]);
    }
}

/// With `-language-version=2.4` the checker is off unless a mode names it, and the annotations are
/// rejected while it is off.
#[test]
fn a_mode_selected_on_an_older_language_version_checks_the_same_declarations() {
    assert_like_kotlinc(
        SCOPES,
        &["-language-version=2.4", "-Xreturn-value-checker=check"],
    );
}

#[test]
fn the_disabled_checker_reports_no_unused_value() {
    assert_like_kotlinc(
        "@kotlin.MustUseReturnValues object O { fun marked(): String = \"\" }\nfun test() { O.marked() }\n",
        &["-Xreturn-value-checker=disable"],
    );
}

#[test]
fn the_full_mode_checks_every_declaration_except_an_ignorable_one() {
    assert_like_kotlinc(SCOPES, &["-Xreturn-value-checker=full"]);
}

const FILE_SCOPE: &str = "\
@file:MustUseReturnValues
package p

fun filed(): String = \"\"

object Inner {
    @IgnorableReturnValue
    fun ignorable(): String = \"\"
}

fun test() {
    filed()
    Inner.ignorable()
}
";

#[test]
fn a_file_annotation_marks_every_declaration_of_the_file() {
    assert_like_kotlinc(FILE_SCOPE, &[]);
}

const INHERITANCE: &str = "\
interface Base {
    @IgnorableReturnValue
    fun ignorable(): String = \"\"
    fun unspecified(): String = \"\"
}

@MustUseReturnValues
interface Marked {
    fun used(): String = \"\"
}

class Impl : Base, Marked {
    override fun ignorable(): String = \"\"
    override fun unspecified(): String = \"\"
    override fun used(): String = \"\"
}

fun test(impl: Impl) {
    impl.ignorable()
    impl.unspecified()
    impl.used()
}
";

#[test]
fn an_override_takes_the_status_of_the_declaration_it_overrides() {
    assert_like_kotlinc(INHERITANCE, &[]);
}

#[test]
fn the_full_mode_leaves_an_override_of_an_unspecified_declaration_alone() {
    assert_like_kotlinc(INHERITANCE, &["-Xreturn-value-checker=full"]);
}

const POSITIONS: &str = "\
@MustUseReturnValues
object M {
    fun marked(): String = \"\"
    fun nullable(): String? = null
    fun nothing(): Nothing = throw IllegalStateException()
    fun unit() {}
}

fun test(s: String?, flag: Boolean) {
    val used = M.marked()
    println(M.marked())
    M.unit()
    s?.length
    M.nullable()!!
    M.nullable() ?: M.marked()
    M.marked() as Any
    if (flag) M.marked() else M.marked()
    try {
        M.marked()
    } finally {
        M.marked()
    }
    \"\".lowercase()
    1.digitToChar()
    println(used)
}
";

#[test]
fn only_a_discarded_value_of_a_usable_type_is_reported() {
    assert_like_kotlinc(POSITIONS, &[]);
}

#[test]
fn a_suppressed_warning_is_not_reported() {
    assert_like_kotlinc(
        "@MustUseReturnValues object M { fun marked(): String = \"\" }\n\
         fun first() { @Suppress(\"RETURN_VALUE_NOT_USED\") M.marked() }\n\
         @Suppress(\"RETURN_VALUE_NOT_USED\") fun second() { M.marked() }\n\
         fun third() { M.marked() }\n",
        &[],
    );
}

/// A suppression written on the operand of `!!`, a cast or an elvis expression covers only that
/// operand.
#[test]
fn a_suppression_on_a_wrapped_operand_covers_only_that_operand() {
    assert_like_kotlinc(
        "@MustUseReturnValues object M {\n\
         \x20   fun nullable(): String? = \"\"\n\
         \x20   fun other(): String? = \"\"\n\
         }\n\
         fun suppressed() { (@Suppress(\"RETURN_VALUE_NOT_USED\") M.nullable())!! }\n\
         fun cast() { (@Suppress(\"RETURN_VALUE_NOT_USED\") M.nullable()) as String }\n\
         fun elvis() { (@Suppress(\"RETURN_VALUE_NOT_USED\") M.nullable()) ?: M.other() }\n\
         fun reported() { M.nullable()!! }\n",
        &[],
    );
}

/// A safe call of a `Unit` function discards nothing anyone can use, although its value is
/// `Unit?`; a function declared to return `Unit?` does return a usable value.
#[test]
fn a_safe_call_of_a_unit_function_is_not_reported() {
    assert_like_kotlinc(
        "@file:MustUseReturnValues\n\
         fun Int.unitExtension() {}\n\
         fun nullableUnit(): Unit? = null\n\
         fun test(n: Int?) {\n\
         \x20   n?.unitExtension()\n\
         \x20   nullableUnit()\n\
         }\n",
        &[],
    );
}

/// A safe call is judged by its selector's own type: a selector declared to return `Unit?` returns
/// a usable value, so `n?.g()` and `n?.p` report as kotlinc does, while `n?.u()` of a `Unit`
/// function does not.
#[test]
fn a_safe_call_of_a_nullable_unit_selector_is_reported() {
    assert_like_kotlinc(
        "@file:MustUseReturnValues\n\
         fun Int.g(): Unit? = null\n\
         fun Int.u() {}\n\
         fun Int.ns(): String? = null\n\
         val Int.p: Unit? get() = null\n\
         fun test(n: Int?) {\n\
         \x20   n?.g()\n\
         \x20   n?.u()\n\
         \x20   n?.ns()\n\
         \x20   n?.p\n\
         }\n",
        &[],
    );
}

#[test]
fn a_discarded_enum_entry_requires_its_value_to_be_used() {
    let source = "\
enum class Flag { LOCAL }
fun probe() {
    Flag.LOCAL
    kotlin.DeprecationLevel.WARNING
    java.time.DayOfWeek.MONDAY
}
fun read() = Flag.LOCAL
";
    assert_like_kotlinc(source, &["-Xreturn-value-checker=full"]);
    assert_like_kotlinc(source, &["-Xreturn-value-checker=disable"]);
    if checker_is_stable() {
        assert_like_kotlinc(source, &[]);
    }
}

/// An extension property read is judged like any other property read.
#[test]
fn a_discarded_extension_property_read_is_reported() {
    assert_like_kotlinc(
        "@file:MustUseReturnValues\n\
         val Int.q: String get() = \"\"\n\
         fun test(n: Int?, m: Int) {\n\
         \x20   m.q\n\
         \x20   n?.q\n\
         }\n",
        &[],
    );
}

#[test]
fn a_contract_description_does_not_discard_its_effects_as_runtime_values() {
    assert_like_kotlinc(
        r#"
import kotlin.contracts.*

@OptIn(ExperimentalContracts::class)
fun declare(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}

@OptIn(ExperimentalContracts::class)
fun ordinary(builder: ContractBuilder, block: () -> Unit) {
    builder.callsInPlace(block, InvocationKind.EXACTLY_ONCE)
    builder.returns()
    Required.value()
}

@MustUseReturnValues
object Required { fun value(): String = "value" }
"#,
        &[],
    );
}

#[test]
fn discarded_results_follow_the_selected_functions_contract() {
    assert_like_kotlinc(
        r#"
@file:MustUseReturnValues

fun required(): Int = 7
@IgnorableReturnValue fun optional(): Int = 8

fun use(block: () -> Int, choose: Boolean, receiver: String?) {
    required()
    run { required() }
    run { optional() }
    run { 42 }
    run(block)
    run { return@run required() }
    run { if (choose) return@run optional(); required() }
    run { when (choose) { true -> required(); false -> optional() } }
    run { try { optional() } catch (e: Exception) { required() } }
    run { run { required() } }
    run(::optional)
    run(::required)
    receiver?.run { required() }
}
"#,
        &[],
    );
}
