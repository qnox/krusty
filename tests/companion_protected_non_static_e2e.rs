//! A subclass using a protected member of its superclass's companion object that is not exposed as
//! a static member: kotlinc reports `SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC` instead of
//! an access error. `@JvmStatic` members are exposed on the superclass, and so are `@JvmField` and
//! `const` members under `AllowAccessToProtectedFieldFromSuperCompanion`. Exposed members stay
//! usable; a use outside any subclass is still an access error.

use super::common;

const SOURCE: &str = "open class Base {
    companion object {
        protected fun bar() {}
        protected fun Int.ext() {}
        protected val prop = 0
        protected var plain = 0
        protected lateinit var late: String
        @JvmStatic protected fun gav() {}
        @JvmStatic protected val jsv = 0
        @JvmField protected val field = 0
        protected const val konst = 1
        val open = 2
    }
}

class Sub : Base() {
    inner class Inner {
        fun use() {
            bar()
            late
        }
    }

    fun test() {
        bar()
        with(1) { ext() }
        prop
        plain
        plain = 2
        late
        Base.bar()
        Base.Companion.bar()
        val reference = ::bar
        val propertyReference = ::prop

        gav()
        jsv
        field
        konst
        open
    }
}

class Outside {
    fun test() {
        Base.bar()
    }
}
";

fn reports(source: &str, args: &[&str]) -> (Vec<String>, Vec<String>) {
    reports_with(source, &[], args)
}

fn reports_with(
    source: &str,
    libraries: &[std::path::PathBuf],
    args: &[&str],
) -> (Vec<String>, Vec<String>) {
    let args = args
        .iter()
        .map(|arg| (*arg).to_string())
        .collect::<Vec<_>>();
    let result =
        common::compiler_diagnostics_with_shared_args(&[("Use.kt", source)], libraries, &args);
    assert_eq!(result.krusty_code, result.reference_code);
    assert!(common::compiler_errors(&result.krusty_stdout).is_empty());
    let render = |diagnostics: Vec<common::CompilerError>| {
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
    (
        render(common::compiler_errors(&result.krusty_stderr)),
        render(common::compiler_errors(&result.reference_stderr)),
    )
}

#[test]
fn a_subclass_cannot_use_a_non_static_protected_companion_member() {
    let (krusty, kotlinc) = reports(SOURCE, &["-no-reflect"]);
    assert_eq!(krusty, kotlinc);
    assert_eq!(kotlinc.len(), 13);
    assert_eq!(
        kotlinc.last().map(String::as_str),
        Some("Use.kt:46:14: cannot access 'fun bar(): Unit': it is protected in 'Base.Companion'.")
    );
}

const GENERIC: &str = "open class GenericBase<T> {
    companion object {
        protected fun bar() {}
    }
}

class GenericSub : GenericBase<String>() {
    fun test() {
        bar()
    }
}
";

/// A generic superclass is not reported: kotlinc reports it only from the 2.5 language feature
/// `ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics`.
#[test]
fn a_generic_superclass_is_not_reported() {
    let (krusty, kotlinc) = reports(GENERIC, &["-no-reflect"]);
    assert_eq!(krusty, kotlinc);
    assert!(kotlinc.is_empty());
}

const QUALIFIED_AND_CONSTANT: &str = "open class Base {
    companion object {
        protected var plain = 0
        protected const val konst = 1
    }
}

class Sub : Base() {
    fun test() {
        Base.Companion.plain = 2
        val reference = ::konst
        val qualified = Base.Companion::konst
    }
}
";

/// A write through the companion is reported like the unqualified one, and a reference to a
/// `const` is not, as a constant needs no annotation to be exposed.
#[test]
fn a_qualified_write_is_reported_and_a_constant_reference_is_not() {
    let (krusty, kotlinc) = reports(QUALIFIED_AND_CONSTANT, &["-no-reflect"]);
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        ["Use.kt:10:24: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported."]
    );
}

const DEPENDENCY: &str = "open class Base {
    companion object {
        protected fun bar() {}
        protected val prop = 0
        @JvmStatic protected fun gav() {}
        @JvmStatic protected val jsv = 0
        @JvmField protected val field = 0
        protected const val konst = 1
    }
}
";

const DEPENDENCY_USE: &str = "class Sub : Base() {
    fun test() {
        bar()
        prop
        gav()
        jsv
        field
        konst
    }
}
";

/// The superclass compiled into a dependency carries its static members as the platform
/// compiled them, so exposure is read from them rather than from annotations in this compilation.
/// kotlinc reports the two non-static uses and none of the exposed members.
#[test]
fn a_dependency_superclass_exposes_its_static_companion_members() {
    let library = common::kotlinc_library(DEPENDENCY).expect("kotlinc builds the dependency");
    let (krusty, kotlinc) = reports_with(DEPENDENCY_USE, &[library], &["-no-reflect"]);
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:3:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
            "Use.kt:4:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
        ]
    );
}

const FIELDS: &str = "open class Base {
    companion object {
        @JvmField protected val field = 1
        @JvmStatic protected val jsv = 1
        @JvmStatic protected fun gav(): Int = 1
        protected const val konst = 1
    }
}

class Sub : Base() {
    fun read(): Int = field + jsv + gav() + konst
}
";

/// Without `AllowAccessToProtectedFieldFromSuperCompanion` a static field exposes nothing: the
/// `@JvmField` and `const` uses are reported and only the `@JvmStatic` members stay usable.
/// A compiled superclass keeps those properties' storage on the outer class, and they are still
/// its companion's members.
#[test]
fn without_its_feature_a_static_field_exposes_no_companion_member() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let arguments = [
        "-no-reflect",
        "-XXLanguage:-AllowAccessToProtectedFieldFromSuperCompanion",
    ];
    if environment_release() >= KotlinVersion::V2_5_0 {
        let arguments = arguments.map(str::to_owned);
        let result = common::compiler_diagnostics_with_shared_args(
            &[("Use.kt", FIELDS)],
            &[common::stdlib_jar()],
            &arguments,
        );
        assert_eq!((result.krusty_code, result.reference_code), (1, 1));
        assert!(result.reference_stderr.contains(
            "error: the following features cannot be disabled manually, because the version they first appeared in is no longer supported:\nAllowAccessToProtectedFieldFromSuperCompanion"
        ));
        assert_eq!(result.krusty_stderr, result.reference_stderr);
        return;
    }
    let (krusty, kotlinc) = reports(FIELDS, &arguments);
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:11:23: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
            "Use.kt:11:45: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
        ]
    );
    let library = common::kotlinc_library(DEPENDENCY).expect("kotlinc builds the dependency");
    let (krusty, kotlinc) = reports_with(DEPENDENCY_USE, &[library], &arguments);
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:3:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
            "Use.kt:4:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
            "Use.kt:7:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
            "Use.kt:8:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.",
        ]
    );
}

// PLATFORM-SPECIFIC: Kotlin/JVM rejects this inherited companion use, and the KLIB targets
// accept the same source. Compare each target against its own reference compiler.
#[test]
fn inherited_protected_companion_access_matches_each_reference_target() {
    use krusty::compilation_target::CompilationTarget;
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

    const SOURCE: &str = "open class Base {
    companion object {
        protected fun secret(): String = \"OK\"
    }
}

class Sub : Base() {
    fun read(): String = secret()
}

fun box(): String = Sub().read()
";
    let sources = [("Use.kt", SOURCE)];
    let jvm = common::compiler_diagnostics(&sources, &[]);
    common::expect_identical_rejection(&jvm, "inherited protected companion access");
    assert_eq!(
        common::compiler_errors(&jvm.reference_stderr),
        [common::CompilerError {
            file: "Use.kt".to_owned(),
            line: 8,
            column: 26,
            message: "using protected members that are not '@JvmStatic' in the superclass companion is not yet supported.".to_owned(),
        }]
    );

    for (target, semantics) in [
        (CompilationTarget::Native, KlibStdlibSemantics::Native),
        (CompilationTarget::WasmJs, KlibStdlibSemantics::Wasm),
        (CompilationTarget::WasmWasi, KlibStdlibSemantics::Wasm),
    ] {
        let accepted = common::CompilerOutcome {
            accepted: true,
            errors: Vec::new(),
        };
        let reference = common::reference_outcome(target, &sources, &[])
            .unwrap_or_else(|| panic!("{target:?} reference is required"));
        assert_eq!(reference, accepted, "{target:?} reference");
        let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
            .unwrap_or_else(|| panic!("{target:?} stdlib is required"));
        let libraries =
            KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
                .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"));
        let records = common::front_end_diagnostic_records_with_provider(
            SOURCE,
            krusty::frontend::PlatformProvider::new(target, Box::new(libraries.for_compilation())),
            &krusty::features::LangFeatures::from_environment(),
        );
        assert!(records.is_empty(), "{target:?} diagnostics: {records:?}");
    }
}

#[test]
fn a_compiled_companion_bridge_exposes_only_its_selected_overload() {
    const LIBRARY: &str = "open class Base {
    companion object {
        @JvmStatic protected fun pick(value: Int): Int = value
        protected fun pick(value: String): String = value
    }
}
";
    const USE: &str = r#"class Sub : Base() {
    fun test() {
        pick(1)
        pick("non-static")
    }
}
"#;
    let library = common::kotlinc_library(LIBRARY).expect("kotlinc builds the overload dependency");
    let (krusty, kotlinc) = reports_with(USE, &[library], &["-no-reflect"]);
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        ["Use.kt:4:9: using protected members that are not '@JvmStatic' in the superclass companion is not yet supported."]
    );
}
