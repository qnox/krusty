//! Multiplatform `expect`/`actual` (JVM model): a platform source set and its `dependsOn` chain
//! compile as ONE set; compact-header actualization excludes every `expect` subtree a matching
//! `actual` (or `actual typealias`) replaces. Gated on
//! `// LANGUAGE: +MultiPlatformProjects`, like kotlinc.

use super::common;

fn run(src: &str) {
    let Some(got) = common::compile_and_run_with_stdlib(src, "MainKt") else {
        panic!("expected the box to compile and run");
    };
    assert_eq!(got, "OK");
}

fn run_source_set_same_as_kotlinc(common_source: &str, platform_source: &str) {
    let classes = common::classes_against_kotlinc_source_set(
        &[
            ("Common.kt", common_source),
            ("Platform.kt", platform_source),
        ],
        1,
    );
    let stdlib = common::stdlib_jar();
    for (compiler, output) in [("kotlinc", &classes.reference), ("krusty", &classes.krusty)] {
        let output = output
            .iter()
            .map(|(name, bytes)| (name.clone(), bytes.clone()))
            .collect::<Vec<_>>();
        let box_class =
            common::find_box_class(&output).unwrap_or_else(|| panic!("{compiler} emitted no box"));
        assert_eq!(
            common::run_box(&output, &box_class, std::slice::from_ref(&stdlib))
                .unwrap_or_else(|| panic!("{compiler} box did not run")),
            "OK",
            "{compiler} source-set box result"
        );
    }
}

/// Expect fun + expect val (extension receivers distinguish the two `k`s) replaced by actuals.
#[test]
fn expect_fun_and_extension_val_actualized() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect fun greet(): String
expect val Int.k: String
expect val String.k: String

actual fun greet(): String = "O"
actual val Int.k: String get() = "K"
actual val String.k: String get() = ""

fun box(): String = greet() + 1.k + "".k
"#);
}

/// `expect class` replaced by an `actual class`; common code constructs and calls it.
#[test]
fn expect_class_actualized_by_class() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect class Box() {
    fun value(): String
}

fun common(): String = Box().value()

actual class Box actual constructor() {
    actual fun value(): String = "OK"
}

fun box(): String = common()
"#);
}

/// `expect class` replaced by an `actual typealias` to an existing class.
#[test]
fn expect_class_actualized_by_typealias() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect class S

fun use(s: S): S = s

actual typealias S = String

fun box(): String = use("OK")
"#);
}

#[test]
fn actual_typealias_rejects_declaration_site_variance() {
    let common_source = r#"expect interface CovariantAlias<out T>
expect interface RegularCall<out T> { fun invoke(): T }
expect interface SuspendingCall<out T> { suspend fun invoke(): T }
expect interface InvariantAlias<T>
"#;
    let platform_source = r#"interface Covariant<out T>
interface Invariant<T>
typealias Ordinary<T> = Covariant<T>
actual typealias CovariantAlias<T> = Covariant<T>
actual typealias RegularCall<T> = () -> T
actual typealias SuspendingCall<T> = suspend () -> T
actual typealias InvariantAlias<T> = Invariant<T>
"#;
    let sources = &[
        ("Common.kt", common_source),
        ("Platform.kt", platform_source),
    ];
    let diagnostics = common::source_set_diagnostics(sources, 1);
    let message = "Aliased class cannot have type parameters with declaration-site variance.";
    assert_eq!(
        diagnostics,
        [4, 5, 6].map(|line| format!("Platform.kt:{line}:1: error: {message}")),
    );
}

#[test]
fn a_common_class_checks_mixed_function_types_in_the_platform_hierarchy() {
    use krusty::source::{SourceFragment, SourceInput};

    let common_source = r#"// LANGUAGE: +MultiPlatformProjects
expect interface Regular { fun invoke(): Int }
expect interface Suspending { suspend fun invoke(): Int }
interface CommonMix : Regular, Suspending
interface CommonSuspend : Suspending
interface CommonSuspendChild : CommonSuspend
"#;
    let platform_source = r#"// LANGUAGE: +MultiPlatformProjects
interface PlatformRegular : () -> Int { override fun invoke(): Int }
interface PlatformSuspending : suspend () -> Int { override suspend fun invoke(): Int }
actual typealias Regular = PlatformRegular
actual typealias Suspending = PlatformSuspending
interface PlatformSuspend : Suspending
interface PlatformSuspendChild : PlatformSuspend
"#;
    let common = SourceFragment::new(0, []);
    let platform = SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(common_source)
            .with_file_stem("Common")
            .common()
            .with_fragment(common),
        SourceInput::kotlin(platform_source)
            .with_file_stem("Platform")
            .with_fragment(platform),
    ];
    let diagnostics = common::front_end_diagnostics_inputs(
        &inputs,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
    );
    let mixed = diagnostics.iter().filter(|message| {
        message.as_str() == "Mixing suspend and non-suspend supertypes is not allowed."
    });
    assert_eq!(
        mixed.count(),
        1,
        "expected one error at CommonMix, got {diagnostics:?}"
    );
}

#[test]
fn a_common_class_checks_function_types_from_platform_only_dependencies() {
    use krusty::source::{SourceFragment, SourceInput};

    let dependencies = common::scratch_dir().expect("allocate platform dependency directory");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::compile_to_dir(
        r#"package dependency
interface RegularTarget : () -> Int { override fun invoke(): Int }
interface SuspendingTarget : suspend () -> Int { override suspend fun invoke(): Int }
"#,
        "Dependency",
        std::slice::from_ref(&stdlib),
        Some(jdk.as_path()),
        &dependencies,
    )
    .expect("compile platform dependency");
    let common = SourceFragment::new(0, []).without_library_provider();
    let platform = SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            r#"// LANGUAGE: +MultiPlatformProjects
expect interface Regular
expect interface Suspending
interface CommonMix : Regular, Suspending
"#,
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            r#"// LANGUAGE: +MultiPlatformProjects
actual typealias Regular = dependency.RegularTarget
actual typealias Suspending = dependency.SuspendingTarget
"#,
        )
        .with_file_stem("Platform")
        .with_fragment(platform),
    ];
    let diagnostics = common::front_end_diagnostics_inputs(
        &inputs,
        &[stdlib, dependencies.clone()],
        Some(jdk.as_path()),
    );
    let _ = std::fs::remove_dir_all(&dependencies);
    assert!(
        diagnostics
            .iter()
            .any(|message| message == "Mixing suspend and non-suspend supertypes is not allowed."),
        "expected a mixed-function-supertype error at CommonMix, got {diagnostics:?}"
    );
}

/// Overloaded expect funs match by arity.
#[test]
fn expect_overloads_match_by_arity() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect fun f(): String
expect fun f(n: Int): String

actual fun f(): String = "O"
actual fun f(n: Int): String = "K"

fun box(): String = f() + f(1)
"#);
}

/// An UNMATCHED `expect` stays in the tree and fails checking — skip, never mis-grade.
#[test]
fn unmatched_expect_fails_compile() {
    let src = r#"// LANGUAGE: +MultiPlatformProjects
expect fun missing(): String

fun box(): String = missing()
"#;
    assert!(
        common::compile_and_run_with_stdlib(src, "MainKt").is_none(),
        "an expect without an actual must not compile"
    );
}

/// Without the language flag, `expect` gets no special treatment (body-less fun fails).
#[test]
fn expect_without_flag_is_not_stripped() {
    let src = r#"expect fun greet(): String
actual fun greet(): String = "OK"

fun box(): String = greet()
"#;
    assert!(
        common::compile_and_run_with_stdlib(src, "MainKt").is_none(),
        "expect/actual outside +MultiPlatformProjects must not resolve"
    );
}

/// The `open val` accessor of an actualized class stays non-final so a common-code subclass can
/// override it (the property analog of the open-member finality rule).
#[test]
fn open_property_accessor_overridable_across_expect_actual() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
class C2 : C1() {
    override val k = "K"
}

expect open class C1() {
    open val k: String
}

actual open class C1 {
    actual open val k = "FAIL"
}

fun box(): String = if (C2().k == "K") "OK" else "FAIL"
"#);
}

/// Parameter defaults live on the `expect` when the actual leaves them bare (kotlinc forbids an
/// actual default unless that diagnostic is suppressed). Stable actualization retains the expect
/// declaration as the Pass-2 expression provider for the actual ABI.
#[test]
fn expect_defaults_are_realized_by_actual() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect fun foo(a: String, b: String = "K"): String

actual fun foo(a: String, b: String): String = a + b

fun box(): String = foo("O")
"#);
}

/// An actual that writes its own defaults (the suppressed `ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS`
/// form) is the expression provider. The expect values are not substituted back in.
#[test]
fn actual_defaults_replace_expect_defaults() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect fun pick(a: Int = 1, b: Int = 2): Int

@Suppress("ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS")
actual fun pick(a: Int = 10, b: Int = 20): Int = a + b

expect fun <T> Array<out T>.copyInto(
    destination: Array<T>, destinationOffset: Int = 0, startIndex: Int = 0, endIndex: Int = size
): Array<T>

@Suppress("ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS")
actual fun <T> Array<out T>.copyInto(
    destination: Array<T>, destinationOffset: Int = 42, startIndex: Int = 43, endIndex: Int = size + 44
): Array<T> {
    destination as Array<Int>
    destination[0] = destinationOffset
    destination[1] = startIndex
    destination[2] = endIndex
    return destination
}

fun box(): String {
    val copied = arrayOf(0, 1, 2).copyInto(arrayOf(0, 1, 2))
    return if (pick() == 30 && copied[0] == 42 && copied[1] == 43 && copied[2] == 47) "OK"
        else "FAIL ${pick()} ${copied[0]} ${copied[1]} ${copied[2]}"
}
"#);
}

/// Default-expression ownership is per parameter. The actual owns every default it writes, while
/// an omitted actual default is inherited from the matching expect declaration. An override keeps
/// that merged provider set instead of collapsing it back to either declaration.
#[test]
fn mixed_actual_and_expect_defaults_reach_direct_and_override_calls() {
    const COMMON: &str = r#"// LANGUAGE: +MultiPlatformProjects
expect fun choose(a: Int = 1, b: Int = 2): Int

expect open class Base() {
    open fun text(a: String = "expect-a", b: String = "expect-b"): String
}
"#;
    const PLATFORM: &str = r#"// LANGUAGE: +MultiPlatformProjects
@Suppress("ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS")
actual fun choose(a: Int = 10, b: Int): Int = a + b

actual open class Base {
    @Suppress("ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS")
    actual open fun text(a: String = "actual-a", b: String): String = a + ":" + b
}

class Derived : Base() {
    override fun text(a: String, b: String): String = a + ":" + b
}

fun box(): String {
    if (choose() != 12) return "top:" + choose()
    if (Base().text() != "actual-a:expect-b") return "base:" + Base().text()
    if (Derived().text() != "actual-a:expect-b") return "derived:" + Derived().text()
    return "OK"
}
"#;
    run_source_set_same_as_kotlinc(COMMON, PLATFORM);
}

/// An interface actual's default is what an override's call site inserts. The expect string is not.
#[test]
fn actual_interface_default_reaches_an_override() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect interface I {
    fun test(source: String = "expect")
}

expect interface J : I

@Suppress("NO_ACTUAL_CLASS_MEMBER_FOR_EXPECTED_CLASS")
actual interface I {
    @Suppress("ACTUAL_FUNCTION_WITH_DEFAULT_ARGUMENTS")
    actual fun test(source: String = "actual")
}

actual interface J : I

interface K : J {
    override fun test(source: String) {
        if (source != "actual") throw AssertionError(source)
    }
}

class L : K

fun box(): String {
    L().test()
    return "OK"
}
"#);
}

/// An expect-owned default may reference a PRIOR parameter — kotlinc guarantees the actual's parameter
/// names match the expect's, so the name binds to the same position.
#[test]
fn expect_default_referencing_prior_parameter() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect fun rep(s: String, t: String = s): String

actual fun rep(s: String, t: String): String = s + t

fun box(): String = if (rep("X") == "XX") "OK" else "FAIL"
"#);
}

/// Constructor defaults keep their expect declaration as the Pass-2 expression provider while
/// the checked FIR and emitted default ABI belong to the actual constructor.
#[test]
fn expect_constructor_default_is_realized_by_actual_constructor() {
    const COMMON: &str = r#"// LANGUAGE: +MultiPlatformProjects
expect class C(value: String = "OK") {
    fun get(): String
}
"#;

    const PLATFORM: &str = r#"// LANGUAGE: +MultiPlatformProjects
actual class C actual constructor(private val value: String) {
    actual fun get(): String = value
}

fun box(): String = C().get()
"#;
    run_source_set_same_as_kotlinc(COMMON, PLATFORM);
}

/// Body-less `expect val`/`var` (incl. extension receivers) parse as headers and strip away.
#[test]
fn expect_properties_including_extensions() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect val v: String
expect val Char.extensionVal: String
expect var String.extensionVar: Char

actual val v: String = ""
actual val Char.extensionVal: String
    get() = toString()
actual var String.extensionVar: Char
    get() = this[0]
    set(value) {}

fun box(): String = v + 'O'.extensionVal + "K".extensionVar
"#);
}

/// An UNMATCHED body-less `expect val` (parser now accepts the header shape) must still fail
/// downstream — never silently emit a property with no backing.
#[test]
fn unmatched_expect_property_fails_compile() {
    let src = r#"// LANGUAGE: +MultiPlatformProjects
expect val v: String

fun box(): String = v
"#;
    assert!(
        common::compile_and_run_with_stdlib(src, "MainKt").is_none(),
        "an expect val without an actual must not compile"
    );
}

/// Defaults on an `expect class` member are checked for the matching actual member, and an
/// overriding subclass inherits them at call sites.
#[test]
fn expect_class_member_defaults_are_realized_by_actual() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect open class C() {
    open fun f(p: Int = 2): String
}

actual open class C {
    actual open fun f(p: Int): String = "C" + p
}

open class D : C() {
    override fun f(p: Int): String = "D" + p
}

fun box(): String {
    if (C().f() != "C2") return "FAIL0"
    if (C().f(9) != "C9") return "FAIL1"
    if (D().f() != "D2") return "FAIL2"
    return "OK"
}
"#);
}

/// An all-`expect` common FILE legitimately emits ZERO classes after stripping (kotlinc's JVM-MPP
/// model: the common source set has no bytecode of its own) — the module must still compile and
/// run. The box-corpus survey used to misreport this shape as an emit bail (its top skip-bucket);
/// this pins the compiler behavior the survey now mirrors.
#[test]
fn all_expect_common_file_module_compiles_and_runs() {
    let Some(out) = common::compile_and_run_files_with_stdlib(&[
        (
            "Common",
            r#"// LANGUAGE: +MultiPlatformProjects
expect class S
expect fun make(): S
"#,
        ),
        (
            "Main",
            r#"actual typealias S = String
actual fun make(): S = "OK"
fun box(): String = make()
"#,
        ),
    ]) else {
        panic!("expected the box to compile and run");
    };
    assert_eq!(out, "OK");
}

/// A typealias-only FILE in a source set emits no classes of its own — the set must still compile
/// and run (the survey's whole-set counterpart is `typealias_only_set_reports_precise_reason`).
#[test]
fn typealias_only_file_in_set_compiles() {
    let Some(out) = common::compile_and_run_files_with_stdlib(&[
        ("Alias", "typealias Greeting = String"),
        ("Main", r#"fun box(): Greeting = "OK""#),
    ]) else {
        panic!("expected the box to compile and run");
    };
    assert_eq!(out, "OK");
}

/// The same `expect class` / `actual typealias` pair split across TWO files. Pass 1 actualizes the
/// expect declaration away, but Pass 2 reparses raw source, so the removal has to be replayed there
/// — otherwise the checker walks a declaration whose signature was deliberately never collected and
/// the compiler aborts instead of compiling.
#[test]
fn expect_class_actualized_by_typealias_across_files() {
    let Some(got) = common::compile_and_run_files_with_stdlib(&[
        (
            "Common",
            "// LANGUAGE: +MultiPlatformProjects\nexpect class S\nexpect fun f0(s: S): S\n",
        ),
        (
            "Main",
            "// LANGUAGE: +MultiPlatformProjects\nactual typealias S = String\n\
             actual fun f0(s: S): S = s\nfun box(): String = f0(\"OK\")\n",
        ),
    ]) else {
        panic!("expected the multi-file expect/actual box to compile and run");
    };
    assert_eq!(got, "OK");
}

/// An `expect class` that writes no constructor has none to actualize (kotlinc gives it no default
/// constructor), so its `actual` may declare any constructor, here with a property parameter.
#[test]
fn expect_class_without_constructor_actualized_by_constructor_property() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect class Holder {
    val t: String
}

fun Holder.read(): String = t

actual class Holder constructor(actual val t: String)

fun box(): String = Holder("OK").read()
"#);
}

/// An `expect` member is actualized by a member the `actual` class inherits from an ordinary
/// supertype, as a fake override.
#[test]
fn expect_member_actualized_by_inherited_member() {
    run(r#"// LANGUAGE: +MultiPlatformProjects
expect class A() {
    fun foo(s: String): String
    val bar: String
}

fun common(): String = A().foo("O") + A().bar

open class Base {
    fun foo(s: String) = s
    val bar: String = "K"
}

actual class A : Base()

fun box(): String = common()
"#);
}

/// A member the `actual` class declares hides only the inherited member it overrides: a different
/// overload of the same name and arity stays in the member scope and actualizes its `expect`.
/// Differential: the reference compiler accepts the split source set, and krusty compiles and runs
/// it.
#[test]
fn inherited_overload_beside_a_declared_one_actualizes_its_expect() {
    const COMMON: &str = "// LANGUAGE: +MultiPlatformProjects\n\
        expect class A() {\n\
        \x20   fun choose(value: Int): String\n\
        }\n\
        fun common(): String = A().choose(1)\n";
    const PLATFORM: &str = "// LANGUAGE: +MultiPlatformProjects\n\
        open class Base {\n\
        \x20   fun choose(value: Int): String = \"OK\"\n\
        }\n\
        actual class A : Base() {\n\
        \x20   fun choose(value: String): String = value\n\
        }\n\
        fun box(): String = common()\n";
    let dir = common::scratch_dir().expect("scratch dir");
    let common_path = dir.join("Common.kt");
    let platform_path = dir.join("Platform.kt");
    std::fs::write(&common_path, COMMON).expect("write the common fragment");
    std::fs::write(&platform_path, PLATFORM).expect("write the platform fragment");
    let reference_out = dir.join("reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (code, reference) = common::kotlinc_compile(&[
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", common_path.to_string_lossy()),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        common_path.to_string_lossy().into_owned(),
        platform_path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(
        (code, reference.as_str()),
        (0, ""),
        "the reference compiler accepts the split source set"
    );
    let got = common::compile_and_run_files_with_stdlib(&[
        ("Common.kt", COMMON),
        ("Platform.kt", PLATFORM),
    ])
    .expect("krusty compiles and runs the split source set");
    assert_eq!(got, "OK");
}

/// A member's header type resolves in its classifier's scope before the file's: `E` in the `expect`
/// constructor names the nested `C.E`, not the top-level `E`, on both sides, so the constructors
/// pair and a call omitting the argument takes the `expect` default `E.O`
/// (multiplatform/k2/defaultArguments/nestedEnumEntryValue.kt). Differential: the reference compiler
/// accepts the split source set, and krusty compiles and runs it.
#[test]
fn an_expect_constructor_parameter_names_a_nested_classifier() {
    const COMMON: &str = "// LANGUAGE: +MultiPlatformProjects\n\
        class E\n\
        expect class C(e: E = E.O) {\n\
        \x20   enum class E {\n\
        \x20       O, K\n\
        \x20   }\n\
        }\n";
    const PLATFORM: &str = "// LANGUAGE: +MultiPlatformProjects\n\
        actual class C actual constructor(e: E) {\n\
        \x20   val result = e\n\
        \x20   actual enum class E {\n\
        \x20       O, K\n\
        \x20   }\n\
        }\n\
        fun box(): String = if (C().result == C.E.O && C(C.E.K).result == C.E.K) \"OK\" else \"fail\"\n";
    let dir = common::scratch_dir().expect("scratch dir");
    let common_path = dir.join("Common.kt");
    let platform_path = dir.join("Platform.kt");
    std::fs::write(&common_path, COMMON).expect("write the common fragment");
    std::fs::write(&platform_path, PLATFORM).expect("write the platform fragment");
    let reference_out = dir.join("reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (code, reference) = common::kotlinc_compile(&[
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", common_path.to_string_lossy()),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        common_path.to_string_lossy().into_owned(),
        platform_path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(
        (code, reference.as_str()),
        (0, ""),
        "the reference compiler accepts the split source set"
    );
    let got = common::compile_and_run_files_with_stdlib(&[
        ("Common.kt", COMMON),
        ("Platform.kt", PLATFORM),
    ])
    .expect("krusty compiles and runs the split source set");
    assert_eq!(got, "OK");
}

/// A `companion { … }` block member claims its `expect` with the `actual` it writes itself: the
/// member is hoisted to a file declaration, and its modifier travels with it
/// (multiplatform/k2/expectStatic.kt). Differential: the reference compiler accepts the split
/// source set, and krusty compiles and runs it.
#[test]
fn a_companion_block_member_actualizes_its_expect() {
    const COMMON: &str = "// LANGUAGE: +MultiPlatformProjects, +CompanionBlocks\n\
        class Input\n\
        enum class Mark { Block, Fail }\n\
        expect class A {\n\
        \x20   companion {\n\
        \x20       val a: Mark\n\
        \x20       fun foo(input: Input): Mark\n\
        \x20   }\n\
        }\n\
        fun common(): Mark = if (A.a == Mark.Block) A.foo(Input()) else Mark.Fail\n";
    const PLATFORM: &str = "// LANGUAGE: +MultiPlatformProjects, +CompanionBlocks\n\
        actual class A {\n\
        \x20   companion {\n\
        \x20       actual val a = Mark.Block\n\
        \x20       actual fun foo(input: Input): Mark = Mark.Block\n\
        \x20   }\n\
        }\n\
        fun box(): String = if (common() == Mark.Block) \"OK\" else \"fail\"\n";
    let dir = common::scratch_dir().expect("scratch dir");
    let common_path = dir.join("Common.kt");
    let platform_path = dir.join("Platform.kt");
    std::fs::write(&common_path, COMMON).expect("write the common fragment");
    std::fs::write(&platform_path, PLATFORM).expect("write the platform fragment");
    let reference_out = dir.join("reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let mut reference_args = common::language_directives::kotlinc_args(COMMON);
    reference_args.extend([
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", common_path.to_string_lossy()),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        common_path.to_string_lossy().into_owned(),
        platform_path.to_string_lossy().into_owned(),
    ]);
    let (code, reference) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc is provisioned");
    assert_eq!(
        (code, common::reported(&reference)),
        (0, Vec::new()),
        "the reference compiler accepts the split source set"
    );
    let got = common::compile_and_run_files_with_stdlib(&[
        ("Common.kt", COMMON),
        ("Platform.kt", PLATFORM),
    ])
    .expect("krusty compiles and runs the split source set");
    assert_eq!(got, "OK");
}

/// An `expect` interface actualized by an `actual typealias` to a Java interface is that interface
/// on the platform. A common declaration that extends it (another `expect` interface, an abstract
/// class) plans its inherited members over the Java interface's members, not over the `expect`
/// declaration's, which the platform does not have (mirai's `MutableQueue`/`MutableDeque`).
///
/// PLATFORM-SPECIFIC: the actuals are `java.util.Queue` and `java.util.Deque`.
#[test]
fn an_expect_interface_actualized_by_a_java_typealias_plans_its_subtypes() {
    const COMMON: &str = r#"// LANGUAGE: +MultiPlatformProjects
expect interface Queueish<E> : MutableCollection<E> {
    override fun add(element: E): Boolean
    fun poll(): E?
}

expect interface Dequeish<E> : Queueish<E> {
    fun addFirst(element: E)
}

abstract class Pile<E> : Queueish<E>

expect fun <E> newDeque(): Dequeish<E>
"#;

    const PLATFORM: &str = r#"// LANGUAGE: +MultiPlatformProjects
actual typealias Queueish<E> = java.util.Queue<E>
actual typealias Dequeish<E> = java.util.Deque<E>

actual fun <E> newDeque(): Dequeish<E> = java.util.ArrayDeque()

fun box(): String {
    val deque = newDeque<String>()
    deque.add("K")
    deque.addFirst("O")
    return deque.poll() + deque.poll()
}
"#;
    run_source_set_same_as_kotlinc(COMMON, PLATFORM);
}

/// An `expect` interface that an `actual typealias` actualizes to a Java interface is that Java
/// interface in the platform compilation. A common class implementing it, and an `expect`
/// interface extending it, inherit the Java interface's members, not the `expect` declaration's.
#[test]
fn an_inherited_default_of_an_alias_actualized_expect_interface_dispatches_through_the_actual() {
    // The checked hierarchy of `Resource` names the expect; the default `twice` is reached and
    // dispatched through `PlatformCloser`, as kotlinc's actualizer substitutes it everywhere.
    let (common, platform) = include_str!(
        "box_regressions/multimodule/multimoduleAliasActualizedExpectInterfaceDefault.kt"
    )
    .split_once("// MODULE: main()()(common)")
    .expect("the regression is a common/main module pair");
    run_source_set_same_as_kotlinc(
        &format!("// LANGUAGE: +MultiPlatformProjects\n{common}"),
        &format!("// LANGUAGE: +MultiPlatformProjects\n{platform}"),
    );
}

/// Every constructor of an `expect` class that a source `actual typealias` actualizes is realized
/// as the constructor of the alias target: a direct call, and a `::PublicName` reference.
#[test]
fn every_constructor_of_a_source_alias_actualized_expect_class_is_realized_as_the_target_constructor(
) {
    let (common, platform) =
        include_str!("box_regressions/multimodule/multimoduleAliasActualizedExpectConstructors.kt")
            .split_once("// MODULE: main()()(common)")
            .expect("the regression is a common/main module pair");
    run_source_set_same_as_kotlinc(
        &format!("// LANGUAGE: +MultiPlatformProjects\n{common}"),
        &format!("// LANGUAGE: +MultiPlatformProjects\n{platform}"),
    );
}

/// A class extending an `expect` class that an `actual typealias` actualizes to `Any` overrides
/// `toString`, and another member of it calls `toString` on an `Any`. The override edge and the
/// call select the same `Any.toString`, so both record the same builtin implementation facts.
#[test]
fn an_override_of_an_any_member_through_an_alias_actualized_expect_base_records_consistent_facts() {
    let (common, platform) = include_str!(
        "box_regressions/multimodule/multimoduleOverriddenAnyMemberOnAliasActualizedBase.kt"
    )
    .split_once("// MODULE: main()()(common)")
    .expect("the regression is a common/main module pair");
    run_source_set_same_as_kotlinc(
        &format!("// LANGUAGE: +MultiPlatformProjects\n{common}"),
        &format!("// LANGUAGE: +MultiPlatformProjects\n{platform}"),
    );
}

#[test]
fn an_inherited_java_default_of_an_alias_actualized_expect_interface_dispatches_through_the_actual()
{
    run_source_set_same_as_kotlinc(
        r#"// LANGUAGE: +MultiPlatformProjects
package p
expect interface Cmp<T> { fun compare(a: T, b: T): Int }
abstract class ByLength : Cmp<String>
"#,
        r#"// LANGUAGE: +MultiPlatformProjects
package p
actual typealias Cmp<T> = java.util.Comparator<T>
class Lengths : ByLength() {
    override fun compare(a: String, b: String): Int = a.length - b.length
}
fun box(): String {
    val reversed = Lengths().reversed()
    if (reversed.compare("a", "bb") <= 0) return "reversed"
    return if (Lengths().thenComparing(reversed).compare("ab", "cd") == 0) "OK" else "thenComparing"
}
"#,
    );
}
