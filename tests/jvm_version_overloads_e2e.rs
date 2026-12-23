//! `@IntroducedAt` on a function's parameters: from Kotlin 2.5 kotlinc's JVM backend publishes, for
//! each release before a parameter was introduced, a deprecated wrapper keeping the parameters
//! introduced up to that release. Wrappers follow every declared member, newest first, and the
//! initial version's last. A wrapper is a function of its own: it forwards to the declaration's
//! `$default` stub, and when it keeps a defaulted parameter it has a `$default` stub too, which
//! evaluates the defaults of the parameters it keeps. Each class is compared byte for byte with
//! kotlinc's.

use super::common;

const FUNCTIONS: &str = "@file:OptIn(ExperimentalVersionOverloading::class)
package p

fun top(a: Int, @IntroducedAt(\"1\") b: String = \"b\", @IntroducedAt(\"2\") c: String = \"c\") =
    a.toString() + b + c

fun String.ext(@IntroducedAt(\"1\") suffix: String = \"\") = this + suffix

fun chained(
    base: Int = 1,
    @IntroducedAt(\"1.9\") minor: Int = 19,
    @IntroducedAt(\"1.10-beta2\") beta: Int = minor + 1,
    @IntroducedAt(\"1.10\") stable: Int = beta + 1,
): String = \"$base/$minor/$beta/$stable\"

fun equivalent(
    @IntroducedAt(\"1\") first: Int = 1,
    @IntroducedAt(\"01\") second: Int = 2,
    @IntroducedAt(\"2\") third: Int = 3,
): Int = first + second + third

fun <T : Number> generic(t: T, @IntroducedAt(\"1\") label: String = \"\"): String = t.toString() + label

fun nested(
    @IntroducedAt(\"1\") first: Int = 1,
    @IntroducedAt(\"1-0.1\") second: Int = 2,
    @IntroducedAt(\"2\") third: Int = 3,
): Int = first + second + third

class C {
    fun member(number: Int, @IntroducedAt(\"1\") extra: String = \"Extra\"): String = number.toString() + extra
    fun String.memberExt(number: Int, @IntroducedAt(\"1\") extra: String = \"Extra\"): String = this + number + extra
}
";

/// Compile `src`, saved as `<stem>.kt`, with kotlinc 2.5.0 and with krusty under that release's
/// language settings, and assert each of `classes` is byte-identical.
fn assert_classes_identical_on_2_5(stem: &str, src: &str, classes: &[&str]) {
    assert_source_set_classes_identical_on_2_5(&[(&format!("{stem}.kt"), src)], classes);
}

fn assert_source_set_classes_identical_on_2_5(sources: &[(&str, &str)], classes: &[&str]) {
    assert_source_set_classes_with_dependency(sources, None, classes);
}

fn assert_source_set_classes_with_dependency(
    sources: &[(&str, &str)],
    dependency: Option<(&str, &str)>,
    classes: &[&str],
) {
    let release = krusty::kotlin_version::KotlinVersion::V2_5_0;
    let name = release.to_string();
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let reference = work.join("kotlinc");
    let mut args = Vec::new();
    let mut features = Vec::new();
    for &(file, source) in sources {
        let path = work.join(file);
        std::fs::write(&path, source).expect("write the fixture");
        args.push(path.to_string_lossy().into_owned());
        args.extend(common::language_directives::kotlinc_args_for(
            release, source,
        ));
        features.extend(common::language_directives::feature_settings(source));
    }
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&name)
        .unwrap_or_else(|| panic!("kotlinc {name}"))
        .join("kotlin-stdlib.jar");
    let mut classpath = vec![stdlib];
    if let Some((filename, source)) = dependency {
        let path = work.join(filename);
        let jar = work.join("dependency.jar");
        std::fs::write(&path, source).expect("write the dependency fixture");
        let dependency_args = [
            path.to_string_lossy().into_owned(),
            "-no-stdlib".to_string(),
            "-cp".to_string(),
            classpath[0].to_string_lossy().into_owned(),
            "-d".to_string(),
            jar.to_string_lossy().into_owned(),
        ];
        let (code, stderr) =
            common::kotlinc_server::kotlinc_compile_for_release(&name, &dependency_args)
                .unwrap_or_else(|| panic!("kotlinc {name}"));
        assert_eq!(code, 0, "dependency {filename}: kotlinc {name}: {stderr}");
        classpath.push(jar);
    }
    let classpath_arg = std::env::join_paths(&classpath).expect("join the classpath");
    args.extend([
        "-no-stdlib".to_string(),
        "-cp".to_string(),
        classpath_arg.to_string_lossy().into_owned(),
        "-d".to_string(),
        reference.to_string_lossy().into_owned(),
    ]);
    let (code, stderr) = common::kotlinc_server::kotlinc_compile_for_release(&name, &args)
        .unwrap_or_else(|| panic!("kotlinc {name}"));
    assert_eq!(code, 0, "{classes:?}: kotlinc {name}: {stderr}");
    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        krusty::language_version::LanguageVersion::default_for(release),
        None,
        &features,
    )
    .expect("release settings");
    let ours = common::source_set_compile::compile(
        sources,
        &classpath,
        Some(common::jdk_modules().as_path()),
        None,
        Some(settings.language_version.metadata_version()),
        &settings,
    )
    .unwrap_or_else(|| panic!("{classes:?}: krusty compiles under {name}"));
    let mut differences = Vec::new();
    for class in classes {
        let expected = std::fs::read(reference.join(format!("{class}.class")))
            .expect("kotlinc emits the class");
        let actual = ours
            .iter()
            .find(|(emitted, _)| emitted.trim_end_matches(".class") == *class)
            .map(|(_, bytes)| bytes)
            .expect("krusty emits the class");
        if &expected != actual {
            differences.push(common::exact_class_difference(class, &expected, actual));
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's build:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn later_default_parameters_keep_their_named_flow_diagnostic() {
    let source = r#"fun direct(a: Int = later, later: Int = 0): Int = a
fun closure(a: () -> Int = { later }, later: Int = 0): Int = a()

@OptIn(ExperimentalVersionOverloading::class)
fun versioned(@IntroducedAt("1") a: Int = later, @IntroducedAt("2") later: Int = 0): Int = a
"#;
    let args = ["-Xrender-internal-diagnostic-names".into()];
    common::assert_error_blocks_match_kotlinc(&[("DefaultParameterReads.kt", source)], &args);
}

#[test]
fn data_class_copy_retains_constructor_parameter_annotations() {
    let source = r#"@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class Mark
data class CopyAnnotation(@Mark val value: Int)
"#;
    common::assert_classes_identical_to_kotlinc("CopyAnnotation", source, &["CopyAnnotation"]);
}

#[test]
fn versioned_data_class_copy_retains_constructor_parameter_annotations() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class Mark

data class VersionedCopy(
    val a: Int,
    @IntroducedAt("1") @Mark val b: String = "B",
    @IntroducedAt("2") val c: String = "C",
    val tail: Long = 1L,
)
"#;
    assert_classes_identical_on_2_5("VersionedCopy", source, &["VersionedCopy"]);
}

#[test]
fn version_wrappers_match_kotlinc() {
    assert_classes_identical_on_2_5(
        "VersionWrappers",
        FUNCTIONS,
        &["p/VersionWrappersKt", "p/C"],
    );
}

#[test]
fn suspend_version_wrappers_preserve_the_tail_call_frame() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package traces

suspend fun versioned(value: Int, @IntroducedAt("1") suffix: String = "K"): String = "$value$suffix"

class Holder {
    suspend fun member(value: Long, @IntroducedAt("1") suffix: String = "K"): String = "$value$suffix"

    @JvmOverloads
    suspend fun ordinary(value: Int, suffix: String = "K"): String = "$value$suffix"
}

suspend fun String.extension(@IntroducedAt("1") suffix: Long = 2L): String = this + suffix
"#;
    common::assert_classes_identical_to_kotlinc(
        "SuspendOverloadTraces",
        source,
        &["traces/SuspendOverloadTracesKt", "traces/Holder"],
    );
}

#[test]
fn versioned_primary_constructors_match_kotlinc() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p

private fun suffixDefault(): String = "K"

class VersionedPrimary(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = suffixDefault(),
) {
    val result = prefix + suffix
}

class AllVersioned(@IntroducedAt("1") val value: String = "OK")
"#;
    assert_classes_identical_on_2_5(
        "VersionedPrimaryConstructors",
        source,
        &[
            "p/VersionedPrimaryConstructorsKt",
            "p/VersionedPrimary",
            "p/AllVersioned",
        ],
    );
}

#[test]
fn a_short_inline_version_wrapper_copies_the_checked_body() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)

private fun identity(x: Int): Int = x
internal inline fun versioned(@IntroducedAt("1") x: Int = 0): Int = identity(x)

fun box(): String {
    if (versioned() != 0) return "fail"
    return "OK"
}

fun splitComparison(amount: Int): Int {
    if (amount !=
        versioned()) return 1
    return 0
}
"#;
    assert_classes_identical_on_2_5("InlineVersionWrapper", source, &["InlineVersionWrapperKt"]);
}

#[test]
fn inline_version_wrappers_outside_the_short_shape_match_kotlinc() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
@file:Suppress("NOTHING_TO_INLINE")

fun seed(): Int = 3
inline fun computedDefault(@IntroducedAt("1") x: Int = seed()): Int = x + 1
inline fun textual(@IntroducedAt("1") s: String = "a"): String = s + "b"
inline fun <T> generic(@IntroducedAt("1") value: T? = null): String = value.toString()
inline fun keptParameter(first: Int, @IntroducedAt("1") second: Int = 2): Int = first + second
inline fun earlyReturn(@IntroducedAt("1") x: Int = 1): Int {
    if (x > 5) return 5
    return x
}
inline fun String.extension(@IntroducedAt("1") suffix: String = "!"): String = this + suffix
inline fun noResult(@IntroducedAt("1") x: Int = 1) {
    seed() + x
}
inline fun declaresLocal(@IntroducedAt("1") x: Int = 2): Int {
    val doubled = x * 2
    return doubled + seed()
}

class Holder {
    inline fun member(@IntroducedAt("1") x: Int = 5): Int = x
    inline fun String.memberExtension(@IntroducedAt("1") suffix: String = "?"): String = this + suffix
}

object Singleton {
    @JvmStatic
    inline fun render(@IntroducedAt("1") x: Int = 4): Int = x
}
"#;
    assert_classes_identical_on_2_5(
        "InlineWrapperShapes",
        source,
        &["InlineWrapperShapesKt", "Holder", "Singleton"],
    );
}

#[test]
fn a_call_omitting_a_member_default_names_its_receivers_after_the_default_stub() {
    let source = r#"class Holder {
    inline fun member(x: Int = 5): Int = x
    inline fun String.memberExtension(suffix: String = "?"): String = this + suffix

    fun useMemberExtension(): String = "a".memberExtension()
}

fun useMember(holder: Holder): Int = holder.member()
"#;
    assert_classes_identical_on_2_5(
        "MemberDefaultCalls",
        source,
        &["MemberDefaultCallsKt", "Holder"],
    );
}

#[test]
fn short_inline_wrapper_markers_use_their_own_jvm_names() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
@file:Suppress("NOTHING_TO_INLINE")

@JvmName("renamed")
inline fun originalName(@IntroducedAt("1") x: Int = 7): Int = x

inline fun uintReturn(@IntroducedAt("1") x: UInt = 71u): UInt = x
"#;
    assert_classes_identical_on_2_5("MarkerNames", source, &["MarkerNamesKt"]);
}

#[test]
fn jvm_overloads_and_versioned_primary_constructors_report_their_clash() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
class Combined @JvmOverloads constructor(val value: String = "OK", @IntroducedAt("1") val ignored: Int = 0)
class All @JvmOverloads constructor(@IntroducedAt("1") x: Int = 0, @IntroducedAt("2") y: Int = 0)
class Only @JvmOverloads constructor(@IntroducedAt("1") val value: Int = 0)
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("Combined.kt", source)]);
}

#[test]
fn secondary_constructor_and_versioned_primary_report_both_clashing_declarations() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
class Secondary(value: Int, @IntroducedAt("1") suffix: String = "") {
    constructor(value: Int) : this(value, "")
}
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("Secondary.kt", source)]);
}

const SINGLETON: &str = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p

object Singleton {
    private val initial = "O"

    @JvmStatic
    fun render(receiver: Singleton = this, @IntroducedAt("1") suffix: String = "K"): String =
        receiver.initial + suffix
}
"#;

#[test]
fn versioned_overrides_forward_to_the_inherited_default_provider() {
    let parents = r#"package p
open class Base {
    open fun render(prefix: String = "O", suffix: String = "K"): String = prefix + suffix
}
interface Renderer {
    fun render(prefix: String = "O", suffix: String = "K"): String
}
"#;
    let overrides = r#"class Child : Base() {
    override fun render(prefix: String, @IntroducedAt("1") suffix: String): String = prefix + suffix
}
class InterfaceChild : Renderer {
    override fun render(prefix: String, @IntroducedAt("1") suffix: String): String = prefix + suffix
}
"#;
    let opt_in = "@file:OptIn(ExperimentalVersionOverloading::class)\n";
    let classes = &["p/Child", "p/InterfaceChild"];
    assert_classes_identical_on_2_5(
        "InheritedVersionWrappers",
        &format!("{opt_in}{parents}{overrides}"),
        classes,
    );
    assert_source_set_classes_identical_on_2_5(
        &[
            ("ParentDefaults.kt", parents),
            (
                "InheritedVersionWrappers.kt",
                &format!("{opt_in}package p\n{overrides}"),
            ),
        ],
        classes,
    );
}

#[test]
fn sibling_default_stubs_use_the_declaring_members_jvm_shapes() {
    let parents = r#"package p
open class PrimitiveBase {
    open fun <T : Int> render(prefix: T, suffix: String = "K"): String = prefix.toString() + suffix
}
open class InternalBase {
    internal open fun render(prefix: String, suffix: String = "K"): String = prefix + suffix
}
@JvmInline value class Prefix(val value: String)
open class ValueBase {
    open fun render(prefix: Prefix, suffix: String = "K"): String = prefix.value + suffix
}
"#;
    let children = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p
class PrimitiveChild : PrimitiveBase() {
    override fun <T : Int> render(prefix: T, @IntroducedAt("1") suffix: String): String = prefix.toString() + suffix
}
class InternalChild : InternalBase() {
    public override fun render(prefix: String, @IntroducedAt("1") suffix: String): String = prefix + suffix
}
class ValueChild : ValueBase() {
    override fun render(prefix: Prefix, @IntroducedAt("1") suffix: String): String = prefix.value + suffix
}
"#;
    assert_source_set_classes_identical_on_2_5(
        &[
            ("ParentDefaults.kt", parents),
            ("VersionedChildren.kt", children),
        ],
        &["p/PrimitiveChild", "p/InternalChild", "p/ValueChild"],
    );
}

#[test]
fn suspend_version_wrappers_keep_annotations_on_erased_bridges() {
    let parents = r#"package p
open class Base<T> {
    open suspend fun render(value: T, suffix: String = "K"): String = error("wrong owner")
}
"#;
    let children = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p
@JvmInline value class Count(val value: Int)
class Child : Base<Count>() {
    override suspend fun render(value: Count, @IntroducedAt("1") suffix: String): String = "${value.value}$suffix"
}
"#;
    assert_source_set_classes_identical_on_2_5(
        &[("GenericDefaults.kt", parents), ("Child.kt", children)],
        &["p/Child"],
    );
}

#[test]
fn versioned_overrides_adapt_value_classes_to_inherited_generic_stubs() {
    let parents = r#"package p
open class Base<T> {
    open fun roundTrip(value: T, suffix: String = "K"): T = value
    open fun roundTripNullable(value: T?, suffix: String = "K"): T? = value
}
interface Token
open class TokenBase<T : Token> {
    open fun roundTrip(value: T, suffix: String = "K"): T = value
}
"#;
    let children = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p
@JvmInline value class Count(val value: Int)
@JvmInline value class Text(val value: String)
@JvmInline value class WrappedToken(val value: Token) : Token
class CountChild : Base<Count>() {
    override fun roundTrip(value: Count, @IntroducedAt("1") suffix: String): Count = Count(value.value + suffix.length)
}
class TextChild : Base<Text>() {
    override fun roundTrip(value: Text, @IntroducedAt("1") suffix: String): Text = Text(value.value + suffix)
    override fun roundTripNullable(value: Text?, @IntroducedAt("1") suffix: String): Text? = value
}
class TokenChild : TokenBase<WrappedToken>() {
    override fun roundTrip(value: WrappedToken, @IntroducedAt("1") suffix: String): WrappedToken = value
}
"#;
    let classes = &["p/CountChild", "p/TextChild", "p/TokenChild"];
    assert_source_set_classes_identical_on_2_5(
        &[("GenericDefaults.kt", parents), ("Children.kt", children)],
        classes,
    );
    assert_source_set_classes_with_dependency(
        &[("Children.kt", children)],
        Some(("GenericDefaults.kt", parents)),
        classes,
    );
}

#[test]
fn an_erasure_bridge_copies_the_target_parameter_annotations() {
    let source = r#"package p
@Target(AnnotationTarget.VALUE_PARAMETER)
@Retention(AnnotationRetention.RUNTIME)
annotation class Marker(val text: String)

interface Erased<T> {
    fun render(value: T): T
}
class ErasedOverride : Erased<String> {
    override fun render(@Marker("erased") value: String): String = value
}
"#;
    assert_classes_identical_on_2_5("ErasedBridgeAnnotations", source, &["p/ErasedOverride"]);
}

#[test]
fn a_versioned_override_uses_the_classpath_providers_default_stub() {
    let dependency = r#"package dep
interface Renderer {
    fun render(prefix: String = "O", suffix: String = "K"): String
}
"#;
    let child = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p
import dep.Renderer
class ExternalChild : Renderer {
    override fun render(prefix: String, @IntroducedAt("1") suffix: String): String = prefix + suffix
}
"#;
    assert_source_set_classes_with_dependency(
        &[("ExternalChild.kt", child)],
        Some(("Renderer.kt", dependency)),
        &["p/ExternalChild"],
    );
}

#[test]
fn a_singleton_wrapper_default_reads_its_static_receiver() {
    assert_classes_identical_on_2_5("SingletonVersions", SINGLETON, &["p/Singleton"]);
}

#[test]
fn a_default_cannot_invoke_a_function_value_from_a_later_version() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
import kotlin.IntroducedAt as Since

private const val VERSION = "2"

fun calculate(@Since(version = VERSION) added: () -> Int = { 42 }, initial: Int = added()) = initial
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("VersionedDefault.kt", source)],
        &[],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_ne!(result.reference_code, 0);
    assert_ne!(result.krusty_code, 0);
    assert_eq!(reference.len(), 1, "{}", result.reference_stderr);
    assert!(reference[0]
        .message
        .starts_with("[INVALID_DEFAULT_VALUE_DEPENDENCY]"));
    let actual =
        common::compiler_errors(&format!("{}{}", result.krusty_stderr, result.krusty_stdout));
    assert_eq!(actual, reference);
}

#[test]
fn private_constructor_wrappers_match_kotlincs_parameter_boundary() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p

enum class VersionedEnum(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = "K",
    @IntroducedAt("2") val punctuation: String = "!",
) {
    FIRST("O"),
    SECOND("A", "B"),
}

class PrivateVersion private constructor(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = "K",
) {
    companion object { fun create() = PrivateVersion("O") }
}

open class ProtectedVersion protected constructor(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = "K",
)
"#;
    assert_classes_identical_on_2_5(
        "ConstructorVisibility",
        source,
        &["p/VersionedEnum", "p/PrivateVersion", "p/ProtectedVersion"],
    );
}

#[test]
fn introduced_parameters_follow_kotlincs_parameter_layout_rules() {
    let source = r#"@file:OptIn(kotlin.ExperimentalVersionOverloading::class)
fun withoutDefault(@IntroducedAt("1") x: Int) = x
fun variadic(@IntroducedAt("1") vararg x: Int) = x.size
fun descending(@IntroducedAt("2") a: Int = 0, @IntroducedAt("1") b: Int = 1) = a + b
fun requiredAfter(@IntroducedAt("1") a: Int = 0, b: Int) = a + b
class SetterSite(
    @setparam:Suppress("INVALID_VERSIONING_ON_NON_OPTIONAL")
    @setparam:IntroducedAt("1") var x: Int = 0,
    val y: Int,
)
class SetterSuppression(
    @setparam:Suppress("INVALID_VERSIONING_ON_NON_OPTIONAL")
    @IntroducedAt("1") var x: Int,
)
class GetterDoesNotSuppressSetter(
    @get:Suppress("INVALID_VERSIONING_ON_NON_OPTIONAL")
    @setparam:IntroducedAt("1") var x: Int,
)
class FieldDoesNotSuppressSetter(
    @field:Suppress("INVALID_VERSIONING_ON_NON_OPTIONAL")
    @setparam:IntroducedAt("1") var x: Int,
)
class ConstructorParameterSuppressesSetter(
    @param:Suppress("INVALID_VERSIONING_ON_NON_OPTIONAL")
    @setparam:IntroducedAt("1") var x: Int,
)
class Constructor(@IntroducedAt("1") val x: Int)
fun allowed(@IntroducedAt("2") a: Int = 0, @IntroducedAt("2") b: Int = 0, body: () -> Int) = a + b + body()
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("ParameterLayout.kt", source)]);
}

#[test]
fn versioning_rejects_context_arguments_without_treating_them_as_default_parameters() {
    let source = r#"// LANGUAGE: +ContextParameters
@file:OptIn(ExperimentalVersionOverloading::class)
import kotlin.IntroducedAt as Introduced

context(@Introduced("1") configured: String)
fun top() = configured

class Host {
    context(@Introduced("1") configured: String)
    fun member() = configured
}

context(@Introduced("1") configured: String)
val property get() = configured

fun outer() {
    context(@Introduced("1") configured: String)
    fun local() = configured
}
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(&[("VersionedContext.kt", source)], &args);
}

#[test]
fn introduced_parameters_follow_kotlincs_callable_owner_rules() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
import kotlin.IntroducedAt

abstract class AbstractOwner {
    abstract fun abstractMember(@IntroducedAt("1") x: Int = 0): Int
    fun finalMember(@IntroducedAt("1") x: Int = 0) = x
}
interface InterfaceOwner {
    fun withBody(@IntroducedAt("1") x: Int = 0) = x
    private fun helper(@IntroducedAt("1") x: Int = 0) = x
}
open class OpenOwner(@IntroducedAt("1") x: Int = 0) {
    open fun openMember(@IntroducedAt("1") x: Int = 0) = x
}
annotation class AnnotationOwner(@IntroducedAt("1") val x: Int = 0)
annotation class ExplicitConstructor constructor(@IntroducedAt("1") val x: Int = 0)
fun enclosing(): Int {
    fun local(@IntroducedAt("1") x: Int = 0) = x
    return local()
}
class FinalOwner {
    fun allowed(@IntroducedAt("1") x: Int = 0) = x
}
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("VersionedOwners.kt", source)]);
}

#[test]
fn versioned_value_constructors_follow_the_resolved_representation() {
    let source = r#"// LANGUAGE: +FullValueClasses
@file:OptIn(ExperimentalVersionOverloading::class)

@JvmInline
value class InlineDefault(@IntroducedAt("2.0") val x: Int = 0)

@JvmInline
value class InlineRequired(@IntroducedAt("2.0") val x: Int)

@JvmInline
value class InlineSecondary(val x: Int) {
    constructor(prefix: String, @IntroducedAt("2.0") postfix: String = "") : this(prefix.length + postfix.length)
}

value class BoxedPair(val x: Int, @IntroducedAt("2.0") val y: Int = 0)
value class BoxedSingle(@IntroducedAt("2.0") val x: Int = 0)
"#;
    let mut args = common::language_directives::kotlinc_args(source);
    args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(&[("ValueClassVersions.kt", source)], &args);
}

#[test]
fn a_descending_version_highlights_the_complete_annotation() {
    let source = r#"@file:OptIn(kotlin.ExperimentalVersionOverloading::class)
fun descending(@IntroducedAt("2") a: Int = 0, @IntroducedAt("1") b: Int = 1) = a + b
"#;
    let outcome = common::compiler_diagnostics_with_shared_args(
        &[("VersionRange.kt", source)],
        &[],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    assert_ne!(outcome.reference_code, 0);
    assert_ne!(outcome.krusty_code, 0);
    let reference = common::compiler_errors(&outcome.reference_stderr);
    let actual_output = format!("{}{}", outcome.krusty_stderr, outcome.krusty_stdout);
    assert_eq!(reference.len(), 1, "{}", outcome.reference_stderr);
    assert!(reference[0]
        .message
        .starts_with("[NON_ASCENDING_VERSION_ANNOTATION]"));
    assert_eq!(common::compiler_errors(&actual_output), reference);

    let annotation = "@IntroducedAt(\"1\")";
    let line = source.lines().nth(1).unwrap();
    let start = line.find(annotation).unwrap();
    let expected = format!("{}{}", " ".repeat(start), "^".repeat(annotation.len()));
    for output in [&outcome.reference_stderr, &actual_output] {
        let mut lines = output
            .lines()
            .skip_while(|line| !line.contains("[NON_ASCENDING_VERSION_ANNOTATION]"));
        lines.next().expect("the error header");
        assert_eq!(lines.next(), Some(line));
        assert_eq!(lines.next(), Some(expected.as_str()));
    }
}

#[test]
fn versioned_secondary_constructors_match_kotlinc() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
package p

class Versioned {
    val result: String

    constructor(
        prefix: String = "O",
        @IntroducedAt("1") suffix: String = "K",
        @IntroducedAt("2") end: String = "",
    )
    {
        result = prefix + suffix + end
    }

    constructor(flag: Boolean) : this(if (flag) "O" else "X")
}

class Enclosing<T> {
    inner class VersionedInner {
        val result: T

        constructor(prefix: T, @IntroducedAt("1") replacement: T = prefix) {
            result = replacement
        }
    }
}
"#;
    assert_classes_identical_on_2_5(
        "SecondaryVersions",
        source,
        &["p/Versioned", "p/Enclosing", "p/Enclosing$VersionedInner"],
    );
}

#[test]
fn versioned_secondary_constructor_clashes_name_every_declaration() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
class Ordinary {
    constructor(first: String)
    constructor(second: String, @IntroducedAt("1") suffix: Int = 0)
}
class Primary(base: Int) {
    constructor(other: Int, @IntroducedAt("1") suffix: String = "") : this(other)
}
class TwoVersioned {
    constructor(value: String, @IntroducedAt("1") extra: Int = 0)
    constructor(label: String, @IntroducedAt("1") extra: Boolean = false)
}
class BothAnnotations {
    @JvmOverloads constructor(value: Int, @IntroducedAt("1") suffix: String = "")
}
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("SecondaryClashes.kt", source)]);
}

#[test]
fn secondary_version_wrapper_owns_the_no_arg_constructor() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
class C(val s: String = "") {
    constructor(@IntroducedAt("1") n: Int = 0) : this(n.toString())
}
"#;
    assert_classes_identical_on_2_5("SecondaryNoArgVersion", source, &["C"]);
}

#[test]
fn prefixed_secondary_version_wrapper_keeps_source_parameter_annotations() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)
@Target(AnnotationTarget.VALUE_PARAMETER)
@Retention(AnnotationRetention.RUNTIME)
annotation class Mark

class Outer {
    inner class Inner {
        constructor(@Mark x: String, @IntroducedAt("1") y: Int = 0) {
            require(x.length >= y)
        }
    }
}
"#;
    assert_classes_identical_on_2_5(
        "SecondaryVersionParameterAnnotations",
        source,
        &["Outer$Inner"],
    );
}

#[test]
fn companion_block_and_companion_extension_version_overloads_match_kotlinc() {
    let source = r#"// LANGUAGE: +CompanionBlocks +CompanionExtensions
@file:OptIn(ExperimentalVersionOverloading::class)

class Owner(
    val prefix: String,
    @IntroducedAt("1") val suffix: String = "Suffix",
) {
    companion {
        fun companionBlockFun(
            number: Int,
            @IntroducedAt("1") extraSuffix: String = "Block",
        ): String = "CompanionBlock" + number + extraSuffix
    }
}

companion fun Owner.companionExtensionFun(
    number: Int,
    @IntroducedAt("1") extraSuffix: String = "Extension",
): String = "CompanionExtension" + number + extraSuffix
"#;
    assert_classes_identical_on_2_5(
        "CompanionVersionOverloads",
        source,
        &["Owner", "CompanionVersionOverloadsKt"],
    );
}

/// The wrapper that keeps no parameter of an inline function with a crossinline default lambda
/// inlines the default: the object the declaration wraps around the lambda is regenerated inside the
/// wrapper, as a class of the wrapper, and is part of the public inline ABI like the declaration's.
#[test]
fn an_inline_version_wrapper_regenerates_the_crossinline_object_of_its_default() {
    let source = r#"@file:OptIn(ExperimentalVersionOverloading::class)

fun invokeVersionedBlock(block: () -> String): String = block()

inline fun crossinlineVersioned(
    @IntroducedAt("1") crossinline block: () -> String = { "O" },
): String = invokeVersionedBlock { block() }
"#;
    assert_classes_identical_on_2_5(
        "CrossinlineVersionedDefault",
        source,
        &[
            "CrossinlineVersionedDefaultKt$crossinlineVersioned$$inlined$crossinlineVersioned$default$1",
            "CrossinlineVersionedDefaultKt$crossinlineVersioned$1",
            "CrossinlineVersionedDefaultKt$crossinlineVersioned$2",
        ],
    );
}
