//! `-Xmulti-platform`, `-Xfragments`, `-Xfragment-sources` and `-Xfragment-refines` as a build tool
//! passes them: one fragment holding every source of a JVM-only module, or a common/platform
//! hierarchy of a multiplatform one. kotlinc's output is then the platform leaf's compilation, and
//! a malformed structure is a configuration error in kotlinc's words.

use std::path::{Path, PathBuf};

use super::common;

const FIRST: &str =
    "package p\nclass A(val x: Int) { fun f() = x + 1 }\nfun top(): String = \"a\"\n";
const SECOND: &str = "package p\nfun useA() = A(1).f()\n";

#[test]
fn an_expect_value_class_omits_its_constructor_only_under_its_feature() {
    let source =
        include_str!("box_regressions/multimodule/expectValueClassWithActualConstructor.kt");
    let (_, fragment) = source.split_once("// FILE: Common.kt\n").unwrap();
    let (common, platform) = fragment
        .split_once("// MODULE: platform()()(common)\n// FILE: Platform.kt\n")
        .unwrap();
    let platform = platform.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    for feature_enabled in [false, true] {
        let compiled = compile_sources(common, &platform, |common, platform| {
            let mut arguments = common_and_jvm(common, platform);
            if feature_enabled {
                arguments
                    .push("-XXLanguage:+AllowExpectValueClassesWithNoPrimaryConstructor".into());
            }
            arguments
        });
        if feature_enabled {
            assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
            assert!(!compiled.kotlinc.2.is_empty());
            assert_eq!(compiled.krusty.0, 0, "{}", compiled.krusty.1);
            assert_eq!(compiled.krusty.2, compiled.kotlinc.2);
        } else {
            assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
            assert!(compiled
                .kotlinc
                .1
                .contains("primary constructor is required for value classes."));
            assert_eq!(compiled.krusty, compiled.kotlinc);
        }
    }
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("compiler output entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(dir)
                    .expect("file below the output root")
                    .to_string_lossy()
                    .into_owned();
                found.push((name, std::fs::read(&path).expect("read output file")));
            }
        }
    }
    found.sort();
    found
}

/// Both compilers over `First.kt Second.kt` with `fragment_arguments`: kotlinc's exit code and
/// stderr, krusty's, and each one's output files. krusty's stdout is its own progress line.
struct Compiled {
    kotlinc: (i32, String, Vec<(String, Vec<u8>)>),
    krusty: (i32, String, Vec<(String, Vec<u8>)>),
}

fn compile(fragment_arguments: impl Fn(&str, &str) -> Vec<String>) -> Compiled {
    compile_sources(FIRST, SECOND, fragment_arguments)
}

/// As [`compile`], over `first` and `second` as `First.kt` and `Second.kt`.
fn compile_sources(
    first_source: &str,
    second_source: &str,
    fragment_arguments: impl Fn(&str, &str) -> Vec<String>,
) -> Compiled {
    compile_sources_with_java(first_source, second_source, None, fragment_arguments)
}

fn compile_sources_with_java(
    first_source: &str,
    second_source: &str,
    java_source: Option<(&str, &str)>,
    fragment_arguments: impl Fn(&str, &str) -> Vec<String>,
) -> Compiled {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let path = |name: &str| -> PathBuf { work.join(name) };
    let text = |path: &Path| path.to_string_lossy().into_owned();
    std::fs::write(path("First.kt"), first_source).expect("write the first source");
    std::fs::write(path("Second.kt"), second_source).expect("write the second source");
    let (first, second) = (text(&path("First.kt")), text(&path("Second.kt")));
    let java = java_source.map(|(name, source)| {
        let source_path = path(name);
        std::fs::write(&source_path, source).expect("write the Java source");
        text(&source_path)
    });
    let arguments = |output: &str| {
        let mut arguments = vec![
            first.clone(),
            second.clone(),
            "-d".to_string(),
            text(&path(output)),
        ];
        arguments.extend(fragment_arguments(&first, &second));
        arguments.extend(java.iter().cloned());
        arguments
    };
    let (code, stderr) =
        common::kotlinc_compile(&arguments("kotlinc")).expect("the reference kotlinc is available");
    let kotlinc = (
        code,
        common::normalize_cli_diagnostic_stream(&stderr, &work),
        files(&path("kotlinc")),
    );
    let result = std::process::Command::new(common::krusty_binary())
        .args(arguments("krusty"))
        .output()
        .expect("run krusty");
    let krusty = (
        result.status.code().expect("krusty exited"),
        common::normalize_cli_diagnostic_stream(&String::from_utf8_lossy(&result.stderr), &work),
        files(&path("krusty")),
    );
    let _ = std::fs::remove_dir_all(work);
    Compiled { kotlinc, krusty }
}

#[test]
fn one_fragment_with_every_source_compiles_as_kotlinc_does() {
    let compiled = compile(|first, second| {
        vec![
            "-Xmulti-platform".to_string(),
            "-Xfragments=main".to_string(),
            format!("-Xfragment-sources=main:{first}"),
            format!("-Xfragment-sources=main:{second}"),
        ]
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""), "kotlinc");
    assert_eq!(
        output
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        [
            "META-INF/main.kotlin_module",
            "p/A.class",
            "p/FirstKt.class",
            "p/SecondKt.class"
        ]
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// kotlinc 2.4.20 treats a fragment name declared twice as one fragment, whether the list repeats
/// it or the argument does.
#[test]
fn a_fragment_declared_twice_compiles_as_kotlinc_does() {
    for fragments in [
        &["-Xfragments=main,main"][..],
        &["-Xfragments=main", "-Xfragments=main"],
    ] {
        let compiled = compile(|first, second| {
            let mut arguments = vec!["-Xmulti-platform".to_string()];
            arguments.extend(fragments.iter().map(ToString::to_string));
            arguments.push(format!("-Xfragment-sources=main:{first}"));
            arguments.push(format!("-Xfragment-sources=main:{second}"));
            arguments
        });
        let (code, stderr, output) = &compiled.kotlinc;
        assert_eq!((*code, stderr.as_str()), (0, ""), "kotlinc {fragments:?}");
        assert_eq!(output.len(), 4, "kotlinc {fragments:?}: {output:?}");
        assert_eq!(compiled.krusty, compiled.kotlinc, "{fragments:?}");
    }
}

#[test]
fn a_source_outside_every_fragment_is_kotlincs_configuration_error() {
    let compiled = compile(|first, _| {
        vec![
            "-Xmulti-platform".to_string(),
            "-Xfragments=main".to_string(),
            format!("-Xfragment-sources=other:{first}"),
        ]
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc");
    assert_eq!(stderr.lines().count(), 3, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc wrote {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// kotlinc reports each repeated `-Xfragment-sources` value and each repeated free spelling once,
/// in first-seen order; `-Xfragment-sources=,` is one empty value.
#[test]
fn repeated_values_are_reported_once_as_kotlinc_does() {
    let compiled = compile(|first, second| {
        vec![
            "-Xfragments=main".to_string(),
            "-Xfragment-sources=bad,bad,other:x,other:x".to_string(),
            "-Xfragment-sources=,".to_string(),
            format!("-Xfragment-sources=main:{second}"),
            first.to_string(),
        ]
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc");
    assert_eq!(stderr.lines().count(), 4, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc wrote {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// The empty name is a fragment: `-Xfragments=` with `-Xfragment-sources=:<file>` compiles.
#[test]
fn the_empty_fragment_name_compiles_as_kotlinc_does() {
    let compiled = compile(|first, second| {
        vec![
            "-Xfragments=".to_string(),
            format!("-Xfragment-sources=:{first}"),
            format!("-Xfragment-sources=:{second}"),
        ]
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""), "kotlinc");
    assert_eq!(output.len(), 4, "kotlinc: {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

fn common_and_jvm(first: &str, second: &str) -> Vec<String> {
    vec![
        "-Xmulti-platform".to_string(),
        "-Xfragments=common,jvm".to_string(),
        format!("-Xfragment-sources=common:{first}"),
        format!("-Xfragment-sources=jvm:{second}"),
        "-Xfragment-refines=jvm:common".to_string(),
    ]
}

#[test]
fn a_common_class_checks_mixed_function_types_in_the_platform_hierarchy() {
    let common = r#"expect interface Regular { fun invoke(value: Int): Int }
expect interface Suspending { suspend fun invoke(): Int }
interface CommonMix : Regular, Suspending
interface CommonSuspend : Suspending
interface CommonSuspendChild : CommonSuspend
"#;
    let platform = r#"interface PlatformRegular : (Int) -> Int { override fun invoke(value: Int): Int }
interface PlatformSuspending : suspend () -> Int { override suspend fun invoke(): Int }
actual typealias Regular = PlatformRegular
actual typealias Suspending = PlatformSuspending
interface PlatformSuspend : Suspending
interface PlatformSuspendChild : PlatformSuspend
"#;
    let compiled = compile_sources(common, platform, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.push("-Xrender-internal-diagnostic-names".into());
        arguments
    });
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert!(compiled
        .kotlinc
        .1
        .contains("[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES]"));
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn a_common_class_checks_same_arity_mixed_function_types_in_the_platform_hierarchy() {
    let common = r#"expect interface Regular { fun invoke(): Int }
expect interface Suspending { suspend fun invoke(): Int }
interface CommonMix : Regular, Suspending
interface CommonSuspend : Suspending
interface CommonSuspendChild : CommonSuspend
"#;
    let platform = r#"interface PlatformRegular : () -> Int { override fun invoke(): Int }
interface PlatformSuspending : suspend () -> Int { override suspend fun invoke(): Int }
actual typealias Regular = PlatformRegular
actual typealias Suspending = PlatformSuspending
interface PlatformSuspend : Suspending
interface PlatformSuspendChild : PlatformSuspend
"#;
    let compiled = compile_sources(common, platform, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.push("-Xrender-internal-diagnostic-names".into());
        arguments
    });
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert!(compiled.kotlinc.2.is_empty(), "{:?}", compiled.kotlinc.2);
    assert_eq!(
        common::compiler_errors(&compiled.kotlinc.1),
        [
            common::CompilerError {
                file: "First.kt".to_string(),
                line: 3,
                column: 1,
                message: "[CONFLICTING_INHERITED_MEMBERS] 'CommonMix' inherits conflicting \
                          members: 'fun invoke(): Int' defined in 'PlatformRegular', \
                          'suspend fun invoke(): Int' defined in 'PlatformSuspending'."
                    .to_string(),
            },
            common::CompilerError {
                file: "First.kt".to_string(),
                line: 3,
                column: 23,
                message: "[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES] Mixing suspend and \
                          non-suspend supertypes is not allowed."
                    .to_string(),
            },
        ],
        "kotlinc: {}",
        compiled.kotlinc.1
    );
    // CONFLICTING_INHERITED_MEMBERS is not emitted here yet and is tracked separately.
    assert_eq!(compiled.krusty.0, 1, "{}", compiled.krusty.1);
    assert!(compiled.krusty.2.is_empty(), "{:?}", compiled.krusty.2);
    assert_eq!(
        common::compiler_errors(&compiled.krusty.1),
        [common::CompilerError {
            file: "First.kt".to_string(),
            line: 3,
            column: 23,
            message: "[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES] Mixing suspend and \
                      non-suspend supertypes is not allowed."
                .to_string(),
        }],
        "krusty: {}",
        compiled.krusty.1
    );
}

#[test]
fn a_common_class_checks_function_types_from_platform_only_dependencies() {
    let dependency = common::kotlinc_lib_out(&[(
        "Dependency.kt",
        r#"package dependency
interface RegularTarget : (Int) -> Int { override fun invoke(value: Int): Int }
interface SuspendingTarget : suspend () -> Int { override suspend fun invoke(): Int }
"#,
    )])
    .expect("the reference kotlinc is available");
    let compiled = compile_sources(
        "expect interface Regular\nexpect interface Suspending\ninterface CommonMix : Regular, Suspending\n",
        "actual typealias Regular = dependency.RegularTarget\nactual typealias Suspending = dependency.SuspendingTarget\n",
        |common, platform| {
            let mut arguments = common_and_jvm(common, platform);
            arguments.extend([
                "-classpath".into(),
                text(&dependency),
                "-Xseparate-kmp-compilation".into(),
                "-Xrender-internal-diagnostic-names".into(),
            ]);
            arguments
        },
    );
    if common_session_lacks_the_standard_library() {
        // kotlinc still reports the mixed supertypes, because the platform-only dependency is on
        // its classpath; krusty refuses the session as it does for every common fragment there.
        assert_eq!(
            common::compiler_errors(&compiled.kotlinc.1),
            [common::CompilerError {
                file: "First.kt".to_string(),
                line: 3,
                column: 23,
                message: "[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES] Mixing suspend and \
                          non-suspend supertypes is not allowed."
                    .to_string(),
            }],
            "kotlinc: {}",
            compiled.kotlinc.1
        );
        assert_eq!(compiled.kotlinc.0, 1);
        assert_eq!(
            compiled.krusty,
            (
                2,
                format!(
                    "krusty: error: kotlinc {} analyzes common fragment `common` without a \
                     standard library unless a fragment dependency is its common KLIB; krusty \
                     does not reproduce that session\n",
                    krusty::kotlin_version::environment_release()
                ),
                Vec::new()
            )
        );
        return;
    }
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert!(compiled
        .kotlinc
        .1
        .contains("[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES]"));
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn a_common_subclass_of_a_typealias_actualized_sealed_class_is_a_sealed_subclass_of_the_actual() {
    let common_source = r#"expect sealed class Base()

class CommonDerived : Base()

fun commonTest(x: Base) = when (x) {
    is CommonDerived -> 1
}
"#;
    let platform_source = r#"actual typealias Base = PlatformBase

sealed class PlatformBase

class PlatformDerived : PlatformBase()

fun exhaustive(x: Base) = when (x) {
    is CommonDerived -> 1
    is PlatformDerived -> 2
}

fun missingCommonSubclass(x: Base) = when (x) {
    is PlatformDerived -> 2
}
"#;
    let compiled = compile_sources(common_source, platform_source, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.extend([
            "-Xrender-internal-diagnostic-names".into(),
            "-no-reflect".into(),
            "-no-stdlib".into(),
            "-classpath".into(),
            common::stdlib_jar()
                .into_os_string()
                .into_string()
                .expect("UTF-8 stdlib path"),
        ]);
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc emitted {output:?}");
    let errors = common::compiler_errors(stderr);
    assert_eq!(errors.len(), 2, "kotlinc: {stderr}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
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
    let compiled = compile_sources(common_source, platform_source, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.extend([
            "-Xrender-internal-diagnostic-names".into(),
            "-no-reflect".into(),
            "-no-stdlib".into(),
            "-classpath".into(),
            common::stdlib_jar()
                .into_os_string()
                .into_string()
                .expect("UTF-8 stdlib path"),
        ]);
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc emitted {output:?}");
    let errors = common::compiler_errors(stderr);
    assert_eq!(errors.len(), 3, "kotlinc: {stderr}");
    assert!(
        errors.iter().all(|error| error
            .message
            .starts_with("[ACTUAL_TYPE_ALIAS_TO_CLASS_WITH_DECLARATION_SITE_VARIANCE]")),
        "kotlinc: {stderr}"
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// Each actual typealias sees the `expect` classes of the fragments it refines, so only the second
/// one closes the loop. krusty followed such a pair forever.
#[test]
fn actual_typealiases_that_expand_into_each_other_are_reported_like_kotlinc() {
    let third_source = "fun use() { A(); B() }\n";
    let compiled = compile_sources_with_java(
        "expect class A\nexpect class B\n",
        "actual typealias A = B\n",
        Some(("Third.kt", "actual typealias B = A\n")),
        |common, first_actual| {
            let second_actual = Path::new(common).with_file_name("Third.kt");
            let platform = Path::new(common).with_file_name("Fourth.kt");
            std::fs::write(&platform, third_source).expect("write the platform source");
            vec![
                platform.to_string_lossy().into_owned(),
                "-Xmulti-platform".into(),
                "-Xfragments=common,first,second,jvm".into(),
                format!("-Xfragment-sources=common:{common}"),
                format!("-Xfragment-sources=first:{first_actual}"),
                format!("-Xfragment-sources=second:{}", second_actual.display()),
                format!("-Xfragment-sources=jvm:{}", platform.display()),
                "-Xfragment-refines=first:common".into(),
                "-Xfragment-refines=second:first".into(),
                "-Xfragment-refines=jvm:second".into(),
            ]
        },
    );
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn actual_typealias_substitution_forms_match_the_reference_compiler() {
    let common_source = r#"expect class Plain<T>
expect class Projected<T>
expect class Nullable<T>
expect class Star<T>
expect class NonNull<T>
expect class Concrete<T>
expect class Nested<T>
"#;
    let platform_source = r#"class Parcel<T>
actual typealias Plain<T> = Parcel<T>
actual typealias Projected<T> = Parcel<out T>
actual typealias Nullable<T> = Parcel<T?>
actual typealias Star<T> = Parcel<*>
actual typealias NonNull<T> = Parcel<T & Any>
actual typealias Concrete<T> = Parcel<Int>
actual typealias Nested<T> = Parcel<List<T>>
"#;
    let compiled = compile_sources(common_source, platform_source, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.extend([
            "-Xrender-internal-diagnostic-names".into(),
            "-no-reflect".into(),
            "-no-stdlib".into(),
            "-classpath".into(),
            common::stdlib_jar()
                .into_os_string()
                .into_string()
                .expect("UTF-8 stdlib path"),
        ]);
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc emitted {output:?}");
    // `Plain`, `Nullable`, `NonNull` and the closed `Concrete` are the accepted controls. The
    // projected and star forms are use-site variance; an argument that wraps a type parameter, as
    // `List<T>` does in `Nested`, is a complex substitution.
    let errors = common::compiler_errors(stderr);
    let codes = errors
        .iter()
        .map(|error| {
            error
                .message
                .split(']')
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            "[ACTUAL_TYPE_ALIAS_WITH_USE_SITE_VARIANCE",
            "[ACTUAL_TYPE_ALIAS_WITH_USE_SITE_VARIANCE",
            "[ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION",
        ],
        "kotlinc: {stderr}"
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn demanded_results_capture_projected_operands_in_the_callers_fragment() {
    let common = r#"package sample

open class Base<T : CharSequence>(val stored: T)
class Wrap<T>(val value: T)
fun <T : CharSequence> wrap(value: Base<T>) = Wrap(value.stored)
class Factory {
    fun <T : CharSequence> wrap(value: Base<T>) = Wrap(value.stored)
}
"#;
    let platform = r#"package sample

class Leaf<T : CharSequence>(value: T) : Base<T>(value)
fun fromLeaf(value: Leaf<*>) = wrap(value)
fun fromBase(value: Base<*>) = wrap(value)
fun fromMember(factory: Factory, value: Leaf<*>) = factory.wrap(value)
"#;
    let compiled = compile_sources(common, platform, common_and_jvm);
    assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "{}", compiled.krusty.1);
    let signatures = |outputs: &[(String, Vec<u8>)]| {
        let (_, bytes) = outputs
            .iter()
            .find(|(name, _)| name == "sample/SecondKt.class")
            .expect("platform facade");
        let class = krusty::jvm::class_node::ClassNode::read(bytes).expect("platform facade");
        class
            .methods
            .into_iter()
            .map(|method| (method.name, method.signature))
            .collect::<Vec<_>>()
    };
    let expected = signatures(&compiled.kotlinc.2);
    assert_eq!(expected.len(), 3);
    assert_eq!(signatures(&compiled.krusty.2), expected);
}

#[test]
fn actual_annotation_typealiases_compare_their_declared_defaults() {
    let common = "package p\nexpect annotation class Defaulted(val count: Int = 42, val label: String = \"OK\")\n@Defaulted fun useDefault() {}\n";
    let platform = "package p\nactual typealias Defaulted = JavaDefaulted\n";
    for (count, expected_exit) in [(42, 0), (239, 1)] {
        let java = format!(
            "package p; public @interface JavaDefaulted {{ int count() default {count}; String label() default \"OK\"; }}"
        );
        let compiled = compile_sources_with_java(
            common,
            platform,
            Some(("JavaDefaulted.java", &java)),
            |first, second| {
                let mut arguments = common_and_jvm(first, second);
                arguments.extend([
                    "-nowarn".to_string(),
                    "-Xrender-internal-diagnostic-names".to_string(),
                ]);
                arguments
            },
        );
        assert_eq!(compiled.kotlinc.0, expected_exit, "{}", compiled.kotlinc.1);
        assert_eq!(compiled.krusty, compiled.kotlinc);
    }
}

#[test]
fn actual_java_annotation_defaults_compare_the_class_of_nested_arrays() {
    let common = "package p\nexpect annotation class Defaulted(val type: kotlin.reflect.KClass<*> = Array<Array<Array<Int>>>::class)\n@Defaulted fun useDefault() {}\n";
    let platform = "package p\nactual typealias Defaulted = JavaDefaulted\n";
    let java = "package p; public @interface JavaDefaulted { Class<?> type() default Integer[][][].class; }";
    let compiled = compile_sources_with_java(
        common,
        platform,
        Some(("JavaDefaulted.java", java)),
        |first, second| {
            let mut arguments = common_and_jvm(first, second);
            arguments.extend([
                "-nowarn".to_string(),
                "-Xrender-internal-diagnostic-names".to_string(),
            ]);
            arguments
        },
    );
    assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);

    let compiled = compile_classpath_annotation_default(common, platform, java);
    assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn actual_java_annotation_defaults_keep_unsigned_class_tokens_distinct() {
    let platform = "package p\nactual typealias Defaulted = JavaDefaulted\n";
    for (kotlin_class, java_class) in [("UInt", "int"), ("UIntArray", "int[]")] {
        let common = format!(
            "package p\nexpect annotation class Defaulted(val type: kotlin.reflect.KClass<*> = {kotlin_class}::class)\n@Defaulted fun useDefault() {{}}\n"
        );
        let java = format!(
            "package p; public @interface JavaDefaulted {{ Class<?> type() default {java_class}.class; }}"
        );
        let source = compile_sources_with_java(
            &common,
            platform,
            Some(("JavaDefaulted.java", &java)),
            |first, second| {
                let mut arguments = common_and_jvm(first, second);
                arguments.extend([
                    "-nowarn".to_string(),
                    "-Xrender-internal-diagnostic-names".to_string(),
                ]);
                arguments
            },
        );
        let classpath = compile_classpath_annotation_default(&common, platform, &java);
        for compiled in [source, classpath] {
            let (reference_exit, reference_stderr, _) = &compiled.kotlinc;
            assert_eq!(*reference_exit, 1, "{reference_stderr}");
            assert_eq!(
                common::compiler_errors(reference_stderr),
                [common::CompilerError {
                    file: "Second.kt".to_string(),
                    line: 2,
                    column: 1,
                    message: "[ACTUAL_ANNOTATION_CONFLICTING_DEFAULT_ARGUMENT_VALUE] Parameter 'type' has conflicting values in 'expect' and 'actual' annotations.".to_string(),
                }],
            );
            assert_eq!(compiled.krusty, compiled.kotlinc);
        }
    }
}

#[test]
fn java_collection_annotation_defaults_keep_the_kotlin_classifier() {
    let platform = "package p\nactual typealias Defaulted = JavaDefaulted\n";
    let java = "package p; public @interface JavaDefaulted { Class<?> type() default java.util.List.class; }";
    for (class, expected_exit) in [("MutableList", 0), ("List", 1)] {
        let common = format!(
            "package p\nexpect annotation class Defaulted(val type: kotlin.reflect.KClass<*> = {class}::class)\n@Defaulted fun useDefault() {{}}\n"
        );
        let compiled = compile_classpath_annotation_default(&common, platform, java);
        assert_eq!(compiled.kotlinc.0, expected_exit, "{}", compiled.kotlinc.1);
        assert_eq!(compiled.krusty, compiled.kotlinc);
    }
}

fn compile_classpath_annotation_default(
    common_source: &str,
    platform_source: &str,
    java_source: &str,
) -> Compiled {
    let (library, _) = common::javac_compile(
        &[("JavaDefaulted.java".to_string(), java_source.to_string())],
        &[],
    )
    .expect("javac compiles the Java annotation");
    let arguments = common_and_jvm_over(library.to_string_lossy().into_owned());
    compile_sources(common_source, platform_source, |first, second| {
        let mut arguments = arguments(first, second);
        arguments.extend([
            "-nowarn".to_string(),
            "-Xrender-internal-diagnostic-names".to_string(),
        ]);
        arguments
    })
}

/// A common fragment the platform fragment refines compiles into the platform's output.
#[test]
fn a_refined_common_fragment_compiles_as_kotlinc_does() {
    let compiled = compile(common_and_jvm);
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""), "kotlinc");
    assert_eq!(output.len(), 4, "kotlinc: {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn jvm_fragments_use_builtin_members_of_the_actual_typealias() {
    let source = include_str!("box_regressions/multimodule/actualAliasBuiltinCrossWidthMembers.kt");
    assert_eq!(builtin_alias_fragment_jvm_answer(source), "OK");
}

pub(super) fn builtin_alias_fragment_jvm_answer(source: &str) -> String {
    let modules =
        krusty::conformance::split_modules(source).expect("the fixture declares its fragments");
    let [common, platform] = modules.as_slice() else {
        panic!("the fixture has one common and one platform fragment");
    };
    let compiled = compile_sources(&common.files[0].1, &platform.files[0].1, |first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.push("-Xexpect-actual-classes".into());
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""));
    assert_eq!(output.len(), 3);
    assert_eq!(compiled.krusty, compiled.kotlinc);
    let reference_classes = output
        .iter()
        .filter_map(|(name, bytes)| {
            name.strip_suffix(".class")
                .map(|name| (name.to_owned(), bytes.clone()))
        })
        .collect::<Vec<_>>();
    common::run_box(&reference_classes, "SecondKt", &[common::stdlib_jar()])
        .expect("JVM kotlinc runs the fragment program")
}

#[test]
fn an_unmatched_expect_names_its_declaring_fragment_and_compilation_as_kotlinc_does() {
    let compiled = compile_sources(
        "expect fun helper(): Int\n",
        "fun use() = helper()\n",
        |first, second| {
            let mut arguments = common_and_jvm(first, second);
            arguments.extend(["-module-name".to_owned(), "example".to_owned()]);
            arguments
        },
    );
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, output.len()), (1, 0), "kotlinc: {stderr}");
    assert_eq!(
        common::compiler_errors(&compiled.krusty.1),
        common::compiler_errors(stderr)
    );
    assert_eq!((compiled.krusty.0, compiled.krusty.2.len()), (1, 0));
}

/// The platform fragment actualizes the common fragment's `expect` declaration, which the common
/// fragment calls.
#[test]
fn an_actual_in_the_platform_fragment_compiles_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect fun top(): String\nfun useTop(): String = top() + \"!\"\n",
        "package p\nactual fun top(): String = \"a\"\n",
        common_and_jvm,
    );
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""), "kotlinc");
    assert_eq!(
        output
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        [
            "META-INF/main.kotlin_module",
            "p/FirstKt.class",
            "p/SecondKt.class"
        ]
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn aliases_inherit_the_restrictions_of_their_resolved_annotation() {
    let source = "package p\ntypealias Direct = kotlin.Deprecated\ntypealias Chain = Direct\ntypealias JvmOnly = kotlin.jvm.JvmName\ntypealias Ordinary = kotlin.Suppress\n";
    for (language, severity, exit) in [("2.3", "WARNING", 0), ("2.4", "ERROR", 1)] {
        let compiled = compile_sources(source, "package other\n", |_, _| {
            vec![
                "-language-version".to_string(),
                language.to_string(),
                "-Xrender-internal-diagnostic-names".to_string(),
            ]
        });
        assert_eq!(compiled.kotlinc.0, exit, "{}", compiled.kotlinc.1);
        assert_eq!(
            compiled
                .kotlinc
                .1
                .matches(&format!(
                    "[TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_{severity}]"
                ))
                .count(),
            3,
            "{}",
            compiled.kotlinc.1,
        );
        assert_eq!(compiled.krusty, compiled.kotlinc);
    }
}

#[test]
fn a_typealias_suppresses_its_own_compiler_required_annotation_warning() {
    let source = r#"package p
@Suppress("TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_WARNING")
typealias Suppressed = kotlin.Deprecated
typealias Visible = kotlin.Deprecated
"#;
    let compiled = compile_sources(source, "package other\n", |_, _| {
        vec![
            "-language-version".into(),
            "2.3".into(),
            "-Xrender-internal-diagnostic-names".into(),
        ]
    });
    let (exit, diagnostics, _) = compiled.kotlinc;
    assert_eq!(exit, 0, "{diagnostics}");
    assert_eq!(
        diagnostics
            .matches("[TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_WARNING]")
            .count(),
        1,
        "{diagnostics}",
    );
    assert_eq!((compiled.krusty.0, compiled.krusty.1), (exit, diagnostics));
}

#[test]
fn aliases_promote_to_errors_with_forbid_type_alias_to_compiler_required_annotation() {
    let source = "package p\ntypealias Direct = kotlin.Deprecated\ntypealias Chain = Direct\ntypealias JvmOnly = kotlin.jvm.JvmName\n";
    let compiled = compile_sources(source, "package other\n", |_, _| {
        vec![
            "-language-version".to_string(),
            "2.3".to_string(),
            "-XXLanguage:+ForbidTypeAliasToCompilerRequiredAnnotation".to_string(),
            "-Xrender-internal-diagnostic-names".to_string(),
        ]
    });
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert_eq!(
        compiled
            .kotlinc
            .1
            .matches("[TYPEALIAS_EXPANDS_TO_COMPILER_REQUIRED_ANNOTATION_ERROR]")
            .count(),
        3,
        "{}",
        compiled.kotlinc.1,
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn the_actual_value_class_supplies_the_jvm_inline_annotation() {
    let compiled = compile_sources(
        r#"package shape
expect value class Value(val number: Int)
fun common(): Int = Value(42).number
"#,
        r#"package shape
@JvmInline
actual value class Value actual constructor(actual val number: Int)
fun box(): String = if (common() == 42) "OK" else "wrong value"
fun main() { check(box() == "OK") }
"#,
        |first, second| {
            let mut arguments = common_and_jvm(first, second);
            arguments.push("-Xexpect-actual-classes".to_string());
            arguments
        },
    );
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, stderr.as_str()), (0, ""));
    assert_eq!(
        output
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        [
            "META-INF/main.kotlin_module",
            "shape/FirstKt.class",
            "shape/SecondKt.class",
            "shape/Value.class"
        ],
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// kotlinc names the first fragment of its depth-first order whose refined fragment does not
/// precede it.
#[test]
fn a_refinement_cycle_is_kotlincs_configuration_error() {
    let compiled = compile(|first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.push("-Xfragment-refines=common:jvm".to_string());
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(
        (*code, stderr.as_str()),
        (
            1,
            "error: there is a cycle in dependencies of module `jvm`\n"
        ),
        "kotlinc"
    );
    assert!(output.is_empty(), "kotlinc wrote {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn an_undeclared_refined_fragment_is_kotlincs_configuration_error() {
    let compiled = compile(|first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.push("-Xfragment-refines=jvm:other,jvm:other".to_string());
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(
        (*code, stderr.as_str()),
        (
            1,
            "error: `-Xfragment-refines=jvm:other` Fragment `other` not found in -Xfragments \
             arguments\n"
        ),
        "kotlinc"
    );
    assert!(output.is_empty(), "kotlinc wrote {output:?}");
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// Without a refinement edge kotlinc's leaf sees no other fragment (`Second.kt` cannot resolve
/// `A`); krusty refuses to fold one in rather than compile what kotlinc rejects.
#[test]
fn a_fragment_the_leaf_does_not_refine_is_refused() {
    let compiled = compile(|first, second| {
        vec![
            "-Xmulti-platform".to_string(),
            "-Xfragments=common,jvm".to_string(),
            format!("-Xfragment-sources=common:{first}"),
            format!("-Xfragment-sources=jvm:{second}"),
        ]
    });
    assert_eq!(compiled.kotlinc.0, 1, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        compiled.krusty,
        (
            2,
            "krusty: error: krusty compiles fragments the leaf refines, but `jvm` does not \
             refine `common`\n"
                .to_string(),
            Vec::new()
        )
    );
}

/// A common source sees its own fragment and the fragments it refines, never the platform leaf
/// that refines it: kotlinc analyzes each fragment as its own module.
fn rejected_in_common(common_source: &str, platform_source: &str) {
    let compiled = compile_sources(common_source, platform_source, common_and_jvm);
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, output.len()), (1, 0), "kotlinc: {stderr}");
    let (krusty_code, krusty_stderr, krusty_output) = &compiled.krusty;
    assert_eq!(
        (*krusty_code, krusty_output.len()),
        (1, 0),
        "krusty: {krusty_stderr}"
    );
    // Each compiler renders the source path its own way; the diagnostics are compared exactly.
    assert_eq!(
        common::compiler_errors(krusty_stderr),
        common::compiler_errors(stderr)
    );
}

#[test]
fn a_common_call_of_a_platform_function_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nfun c() = platformOnly()\n",
        "package p\nfun platformOnly() = 1\n",
    );
}

#[test]
fn a_common_signature_naming_a_platform_class_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nfun c(value: PlatformOnly): Int = 1\n",
        "package p\nclass PlatformOnly\n",
    );
}

#[test]
fn a_common_read_of_a_platform_property_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nfun c() = platformOnly + 1\n",
        "package p\nval platformOnly = 1\n",
    );
}

#[test]
fn a_common_call_of_a_platform_overload_binds_the_common_one_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nfun f(value: Any) = \"any\"\nfun c() = f(1)\n",
        "package p\nfun f(value: Int) = \"int\"\nfun j() = f(1)\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn a_common_signature_naming_a_platform_alias_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nfun c(value: Alias): Int = 1\n",
        "package p\ntypealias Alias = Int\n",
    );
}

#[test]
fn a_common_call_of_an_actual_only_member_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nexpect class Box()\nfun c() = Box().platformOnly()\n",
        "package p\nactual class Box actual constructor() {\n    fun platformOnly() = 1\n}\n",
    );
}

#[test]
fn a_common_read_of_an_actual_only_property_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nexpect class Box()\nfun c() = Box().extra\n",
        "package p\nactual class Box actual constructor() {\n    val extra = 1\n}\n",
    );
}

#[test]
fn a_no_arg_constructor_calls_the_actualized_superclass_default() {
    let common = "package p\nannotation class NoArg\nexpect open class DefaultBase(value: String = \"base\") {\n    val value: String\n}\n@NoArg\nclass Child(val child: String) : DefaultBase()\n";
    let platform = "package p\nactual open class DefaultBase actual constructor(actual val value: String)\nfun box(): String {\n    val child = Child::class.java.getDeclaredConstructor().newInstance()\n    return if (child.value == \"base\") \"OK\" else \"wrong superclass default\"\n}\n";
    let compiled = compile_sources(common, platform, |first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.push("-nowarn".to_string());
        arguments.extend(super::compiler_plugin_fixture::plugin_switches(
            "noarg-compiler-plugin.jar",
            "org.jetbrains.kotlin.noarg",
            &["annotation=p.NoArg"],
        ));
        arguments
    });
    assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "{}", compiled.krusty.1);
    assert_eq!(compiled.krusty.2, compiled.kotlinc.2);
    let classes = compiled
        .krusty
        .2
        .into_iter()
        .filter_map(|(name, bytes)| {
            name.strip_suffix(".class")
                .map(|name| (name.to_owned(), bytes))
        })
        .collect::<Vec<_>>();
    let box_class = common::find_box_class(&classes).expect("a class declaring box()");
    assert_eq!(
        common::run_box(&classes, &box_class, &[common::stdlib_jar()]).as_deref(),
        Some("OK")
    );
}

#[test]
fn a_common_call_of_an_actual_only_constructor_is_kotlincs_missing_parameter() {
    rejected_in_common(
        "package p\nexpect class Box()\nfun c() = Box(x = 1)\n",
        "package p\nactual class Box actual constructor() {\n    constructor(x: Int) : this()\n}\n",
    );
}

#[test]
fn a_common_call_of_an_expect_member_binds_its_actual_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect class Box() {\n    fun shared(): Int\n}\nfun c() = Box().shared()\n",
        "package p\nactual class Box actual constructor() {\n    actual fun shared() = 1\n    fun platformOnly() = shared()\n}\nfun j() = Box().platformOnly() + c()\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_read_of_a_platform_object_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nfun c() { val value = PlatformOnly }\n",
        "package p\nobject PlatformOnly\n",
    );
}

#[test]
fn a_common_import_of_a_platform_function_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nimport p.platformOnly\nfun c(): Int = 1\n",
        "package p\nfun platformOnly() = 1\n",
    );
}

#[test]
fn an_inferred_common_signature_binds_the_platform_actual_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect fun top(): String\nfun inferred() = top()\n",
        "package p\nactual fun top(): String = \"a\"\nfun j() = inferred()\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn a_common_supertype_actualized_by_a_platform_alias_compiles_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\nclass Guarded : Lock() {\n    fun value() = 1\n}\nfun read(guarded: Guarded) = guarded.value()\n",
        "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    // kotlinc also warns that expect/actual classes are Beta, which krusty does not report yet.
    let beta_warnings = compiled
        .kotlinc
        .1
        .lines()
        .filter(|line| line.contains(": warning: 'expect'/'actual' classes"))
        .count();
    assert_eq!(beta_warnings, 2, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (
            compiled.krusty.0,
            compiled.krusty.1.as_str(),
            &compiled.krusty.2
        ),
        (compiled.kotlinc.0, "", &compiled.kotlinc.2)
    );
}

const ALIASED_LOCK: &str =
    "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\n";

#[test]
fn a_common_call_of_an_alias_target_member_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nexpect open class Lock()\nfun c(lock: Lock) { lock.lock() }\nfun d(lock: Lock) = lock.newCondition()\n",
        ALIASED_LOCK,
    );
}

#[test]
fn a_common_member_call_distinguishes_expects_with_the_same_actual_type() {
    let common = "package p\nexpect class First\nexpect class Second\nexpect interface Contract { fun acceptToken(value: First): Int }\nfun rejected(contract: Contract, value: Second): Int = contract.acceptToken(value)\n";
    let platform = "package p\nclass Shared\nactual typealias First = Shared\nactual typealias Second = Shared\nactual interface Contract { actual fun acceptToken(value: Shared): Int }\n";
    let compiled = compile_sources(common, platform, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.push("-Xrender-internal-diagnostic-names".into());
        arguments
    });
    let (exit, diagnostics, _) = compiled.kotlinc;
    assert_eq!(exit, 1, "{diagnostics}");
    assert_eq!(
        diagnostics.matches("[ARGUMENT_TYPE_MISMATCH]").count(),
        1,
        "{diagnostics}"
    );
    assert_eq!((compiled.krusty.0, compiled.krusty.1), (exit, diagnostics));
}

#[test]
fn a_common_expect_supertype_remains_visible_through_platform_inheritance() {
    let source = include_str!(
        "box_regressions/multimodule/commonExpectSupertypeThroughPlatformInheritance.kt"
    );
    let modules =
        krusty::conformance::split_modules(source).expect("the fixture declares its fragments");
    let [common, platform] = modules.as_slice() else {
        panic!("the fixture has one common and one platform fragment");
    };
    let compiled = compile_sources(&common.files[0].1, &platform.files[0].1, common_and_jvm);
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_alias_actualized_class_is_not_its_target_as_kotlinc_says() {
    rejected_in_common(
        "package p\nexpect open class Lock()\nfun c(lock: Lock): java.util.concurrent.locks.ReentrantLock = lock\n",
        ALIASED_LOCK,
    );
}

#[test]
fn a_common_call_of_the_alias_target_itself_compiles_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\nfun c() = java.util.concurrent.locks.ReentrantLock().isLocked\n",
        ALIASED_LOCK,
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_call_of_an_alias_actualized_expect_member_binds_the_target_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock() {\n    fun lock()\n}\nfun c(lock: Lock): Lock { lock.lock(); return lock }\nclass Guarded(val l: Lock)\n",
        "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\nfun j() = c(java.util.concurrent.locks.ReentrantLock()).isLocked && Guarded(Lock()).l.isLocked\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_constructor_call_reaches_its_source_typealias_target() {
    let compiled = compile_sources(
        "package p\nexpect class PublicName(value: String)\nfun create() = PublicName(\"OK\")\n",
        "package p\nclass Impl(val value: String)\nactual typealias PublicName = Impl\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        compiled.krusty.0, compiled.kotlinc.0,
        "krusty: {}",
        compiled.krusty.1
    );
    assert_eq!(compiled.krusty.2, compiled.kotlinc.2);
}

#[test]
fn every_declared_use_of_an_alias_actualized_expect_class_matches_kotlinc() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\nclass Holder(val a: Lock?) {\n    constructor(x: Int) : this(null)\n    var b: Lock? = null\n    fun m(l: Lock): Lock? = l\n    fun Lock.ext(): Int = 1\n}\nfun Lock.top(): Map<String, Lock> = mapOf()\nval shared: Lock? = null\nfun d(lock: Lock) = lock\nopen class Sub : Lock()\n",
        "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\nfun j(l: Lock): Lock = l\nclass JHolder(val l: Lock)\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_subclass_of_an_expect_class_actualized_as_any_matches_kotlinc() {
    let compiled = compile_sources(
        "package p\nexpect open class Lockable()\nexpect open class ThreadLocal<T>() {\n    fun get(): T?\n}\nabstract class Factory<T>(val name: String) : Lockable() {\n    val local: ThreadLocal<T> = ThreadLocal()\n    fun read(): T? = local.get()\n}\nclass Scope : Lockable()\n",
        "package p\nactual typealias Lockable = Any\nactual typealias ThreadLocal<T> = java.lang.ThreadLocal<T>\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_common_alias_of_an_alias_actualized_expect_class_stays_the_expect_class_as_kotlinc_says() {
    rejected_in_common(
        "package p\nexpect open class Lock()\ntypealias Local = Lock\nfun h(l: Local) = l.isLocked\n",
        ALIASED_LOCK,
    );
}

#[test]
fn common_aliases_and_bounds_of_an_alias_actualized_expect_class_match_kotlinc() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\ntypealias Local = Lock\nfun <T : Lock> f(t: T): T = t\nfun g(l: Local): Local = l\nclass Box<T : Lock>(val t: T)\n",
        ALIASED_LOCK,
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn function_types_projections_and_bounds_naming_an_alias_actualized_expect_class_match_kotlinc() {
    let compiled = compile_sources(
        concat!(
            "package p\nexpect open class Lock()\n",
            "fun a(x: (Lock) -> Lock): Lock.(Lock?) -> Lock? = { it }\n",
            "fun b(y: MutableList<out Lock?>, z: Array<in Lock>): Array<in Lock> = z\n",
            "suspend fun s(f: suspend (Lock) -> Lock): Lock = f(Lock())\n",
            "class Bound<T : Lock, U>(val u: U) where U : Lock?\n",
            "fun <T> c(t: T): T where T : Lock = t\n",
            "val Lock.p: List<Lock>? get() = null\n",
        ),
        concat!(
            "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\n",
            "fun use(l: Lock, b: Bound<Lock, Lock?>): Boolean = c(l).isLocked && ",
            "a { it }(l, b.u) == null && b(mutableListOf(l), arrayOf<Any>(l)).size == 1 && l.p == null\n",
        ),
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_platform_call_of_a_common_extension_of_an_alias_actualized_expect_class_matches_kotlinc() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\nfun Lock.q(): Int = 1\nval Lock.p: Int get() = 2\n",
        concat!(
            "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\n",
            "fun use(l: Lock) = l.q() + l.p\n",
            "fun target(l: java.util.concurrent.locks.ReentrantLock) = l.q()\n",
        ),
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_platform_call_of_a_common_generic_extension_of_an_alias_actualized_expect_class_matches_kotlinc(
) {
    let compiled = compile_sources(
        concat!(
            "package p\nexpect open class Ref<V>()\n",
            "fun <T> Ref<T>.peekOrNull(): T? = null\nfun Ref<String>.joined(): String = \"\"\n",
        ),
        concat!(
            "package p\nactual typealias Ref<V> = java.util.concurrent.atomic.AtomicReference<V>\n",
            "fun use(s: Ref<String>): String? = s.peekOrNull() ?: s.joined()\n",
            "fun target(s: java.util.concurrent.atomic.AtomicReference<Int>): Int? = s.peekOrNull()\n",
        ),
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

#[test]
fn a_classifier_nested_in_an_alias_actualized_expect_class_is_the_targets_nested_class() {
    let compiled = compile_sources(
        "package p\nexpect class Outer() {\n    class Nested()\n}\nfun n(x: Outer.Nested): Outer.Nested = x\n",
        "package p\nclass OuterImpl { class Nested }\nactual typealias Outer = OuterImpl\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "krusty: {}", compiled.krusty.1);
    // Every class and every method is kotlinc's. The facade's metadata still names the target's
    // nested class where kotlinc keeps the expect's own `Outer.Nested`, so it is compared by name.
    let without_facade = |output: &[(String, Vec<u8>)]| {
        output
            .iter()
            .map(|(path, bytes)| {
                (
                    path.clone(),
                    (!path.ends_with("FirstKt.class")).then_some(bytes.clone()),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        without_facade(&compiled.krusty.2),
        without_facade(&compiled.kotlinc.2)
    );
}

/// A common call of an `expect` function binds the `expect` declaration, so its result is typed in
/// the common fragment's terms: an alias-actualized `expect` class stays that class, not the
/// alias's target the `actual` is written in.
#[test]
fn a_common_call_of_an_expect_function_typed_by_an_alias_actualized_class_matches_kotlinc() {
    let compiled = compile_sources(
        "package p\nexpect open class Lock()\nexpect fun make(): Lock\nexpect fun take(lock: Lock): Int\nexpect val shared: Lock\nfun c(): Lock = make()\nfun d(lock: Lock): Int = take(lock)\nfun e(): Lock = shared\nfun f(): Int = take(make())\n",
        "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\nactual fun make(): Lock = Lock()\nactual fun take(lock: Lock): Int = lock.holdCount\nactual val shared: Lock = Lock()\nfun j() = c().isLocked && e().isLocked && d(Lock()) == f()\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

/// The result of a common call of an `expect` function is the common fragment's `expect` class,
/// which declares none of the alias target's members.
#[test]
fn a_common_read_of_an_alias_target_member_on_an_expect_result_is_kotlincs_unresolved_reference() {
    rejected_in_common(
        "package p\nexpect open class Lock()\nexpect fun make(): Lock\nfun c() = make().isLocked\n",
        "package p\nactual typealias Lock = java.util.concurrent.locks.ReentrantLock\nactual fun make(): Lock = Lock()\n",
    );
}

/// A common call of an inline `expect` function, bound by the `expect`'s own bound on an
/// alias-actualized interface, inlines the body of the `actual` replacing it.
#[test]
fn a_common_call_of_an_inline_expect_function_inlines_its_actual_as_kotlinc_does() {
    let compiled = compile_sources(
        "package p\nexpect interface Closer {\n    fun close()\n}\nexpect inline fun <C : Closer, R> C.use(block: (C) -> R): R\nfun <C : Closer, R> C.withUse(block: C.() -> R): R = use(block)\n",
        "package p\nactual typealias Closer = java.io.Closeable\nactual inline fun <C : Closer, R> C.use(block: (C) -> R): R = try { block(this) } finally { close() }\nfun j() = java.io.StringReader(\"a\").withUse { read() }\n",
        common_and_jvm,
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

/// A dependency, built by kotlinc, whose interface an actual class implements by delegation. Each
/// member is one the `expect` side can state or one it must not accept.
const SPEAKING: &str = "package lib\n\
    interface Source {\n\
    \x20   val label: String\n\
    \x20   fun pick(from: String): String\n\
    \x20   fun <T> answer(): String\n\
    \x20   fun ping()\n\
    }\n\
    class Impl : Source {\n\
    \x20   override val label: String get() = \"l\"\n\
    \x20   override fun pick(from: String): String = from\n\
    \x20   override fun <T> answer(): String = \"a\"\n\
    \x20   override fun ping() {}\n\
    }\n";

const SPEAKER_ACTUAL: &str = "package p\nactual class Speaker : lib.Source by lib.Impl()\n";

fn common_and_jvm_over(library: String) -> impl Fn(&str, &str) -> Vec<String> {
    move |first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.extend(["-classpath".to_string(), library.clone()]);
        arguments
    }
}

/// An `expect` member an actual class inherits from a dependency supertype is implemented by it
/// only when kind, name, inputs, result and mutability all agree.
#[test]
fn an_expect_member_is_implemented_by_the_inherited_dependency_member_it_matches() {
    let library = common::kotlinc_library(SPEAKING).expect("kotlinc builds the dependency");
    let compiled = compile_sources(
        "package p\nexpect class Speaker {\n    val label: String\n    fun pick(from: String): String\n    fun ping()\n}\n",
        SPEAKER_ACTUAL,
        common_and_jvm_over(library.to_string_lossy().into_owned()),
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "krusty: {}", compiled.krusty.1);
    // Acceptance is what this pins: the delegating class's bytes are another comparison's concern.
    let names = |files: &[(String, Vec<u8>)]| {
        files
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&compiled.krusty.2), names(&compiled.kotlinc.2));
}

fn rejected_over_dependency(common_source: &str, reference_names_an_incompatible_pair: bool) {
    let library = common::kotlinc_library(SPEAKING).expect("kotlinc builds the dependency");
    let compiled = compile_sources(
        common_source,
        SPEAKER_ACTUAL,
        common_and_jvm_over(library.to_string_lossy().into_owned()),
    );
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, output.len()), (1, 0), "kotlinc: {stderr}");
    let (krusty_code, krusty_stderr, krusty_output) = &compiled.krusty;
    assert_eq!(
        (*krusty_code, krusty_output.len()),
        (1, 0),
        "krusty: {krusty_stderr}"
    );
    let reference = common::compiler_errors(stderr);
    let krusty = common::compiler_errors(krusty_stderr);
    if !reference_names_an_incompatible_pair {
        assert_eq!(krusty, reference);
        return;
    }
    // kotlinc words a member that exists but disagrees as an incompatible pair; krusty reports an
    // unmatched `expect` member the one way it always has. Both reject the class at one position,
    // and the two complete spellings are pinned side by side.
    let positions = |errors: &[common::CompilerError]| {
        errors
            .iter()
            .map(|error| (error.file.clone(), error.line, error.column))
            .collect::<Vec<_>>()
    };
    let messages = |errors: &[common::CompilerError]| {
        errors
            .iter()
            .map(|error| error.message.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(positions(&krusty), positions(&reference));
    assert_eq!(
        messages(&reference),
        ["'actual class Speaker : Source' contains an incompatible pair of 'expect' and 'actual' member declarations."]
    );
    assert_eq!(
        messages(&krusty),
        ["'actual class Speaker : Source' has no corresponding members for 'expect' class members:"]
    );
}

/// A generic dependency member is not the non-generic `expect` member of its name.
#[test]
fn a_generic_inherited_dependency_member_does_not_implement_a_non_generic_expect_member() {
    rejected_over_dependency(
        "package p\nexpect class Speaker {\n    fun answer(): String\n}\n",
        false,
    );
}

/// An ordinary dependency function is not the `suspend` `expect` function of its name.
#[test]
fn an_ordinary_inherited_dependency_function_does_not_implement_a_suspend_expect_function() {
    rejected_over_dependency(
        "package p\nexpect class Speaker {\n    suspend fun ping()\n}\n",
        true,
    );
}

const LIBRARY: &str = "package dep\nfun shared(): Int = 41\ninternal fun hidden(): Int = 1\n";

fn dependency_library() -> PathBuf {
    common::kotlinc_lib_out(&[("Dep.kt", LIBRARY)]).expect("the reference kotlinc is available")
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Whether the reference release analyzes a common fragment without a standard library when no
/// fragment dependency is the standard library's common KLIB.
fn common_session_lacks_the_standard_library() -> bool {
    krusty::kotlin_version::ReferenceProfile::of_release(
        krusty::kotlin_version::environment_release(),
    )
    .has(krusty::kotlin_version::Quirk::FragmentSessionLacksJvmStandardLibrary)
}

/// Before 2.5 kotlinc's session for common fragment `common` has no standard library: `Int` and
/// the ignored dependency are unresolved references there, given as `(file, line, column,
/// reference)`. krusty refuses that session rather than reproduce it.
fn expect_common_session_without_the_standard_library(
    compiled: &Compiled,
    unresolved: &[(&str, usize, usize, &str)],
) {
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!((*code, output.len()), (1, 0), "kotlinc: {stderr}");
    assert_eq!(
        common::compiler_errors(stderr),
        unresolved
            .iter()
            .map(|&(file, line, column, reference)| common::CompilerError {
                file: file.to_string(),
                line,
                column,
                message: format!("unresolved reference '{reference}'."),
            })
            .collect::<Vec<_>>(),
        "kotlinc: {stderr}"
    );
    // Each error is its line, the source line, and the caret line; kotlinc says nothing else.
    assert_eq!(
        stderr.lines().count(),
        unresolved.len() * 3,
        "kotlinc: {stderr}"
    );
    assert_eq!(
        compiled.krusty,
        (
            2,
            format!(
                "krusty: error: kotlinc {} analyzes common fragment `common` without a standard \
                 library unless a fragment dependency is its common KLIB; krusty does not \
                 reproduce that session\n",
                krusty::kotlin_version::environment_release()
            ),
            Vec::new()
        )
    );
}

/// A fragment dependency does not add a class directory to the compilation's classpath.
#[test]
fn an_unindexed_fragment_dependency_is_unresolved_as_in_kotlinc() {
    let library = dependency_library();
    let compiled = compile_sources(
        "package p\nfun fromCommon(): Int = dep.shared()\n",
        "package p\nfun fromJvm(): Int = dep.shared()\n",
        |first, second| {
            let mut arguments = common_and_jvm(first, second);
            arguments.push(format!("-Xfragment-dependency=common:{}", text(&library)));
            arguments.push("-Xseparate-kmp-compilation".to_string());
            arguments
        },
    );
    if common_session_lacks_the_standard_library() {
        expect_common_session_without_the_standard_library(
            &compiled,
            &[
                ("First.kt", 2, 19, "Int"),
                ("First.kt", 2, 25, "dep"),
                ("Second.kt", 2, 22, "dep"),
            ],
        );
        return;
    }
    assert_eq!(compiled.kotlinc.0, 1, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

/// The JVM class finder uses a matching indexed class directory in both fragments.
#[test]
fn an_indexed_fragment_dependency_compiles_as_in_kotlinc() {
    let library = dependency_library();
    let compiled = compile_sources(
        "package p\nfun fromCommon(): Int = dep.shared()\n",
        "package p\nfun fromJvm(): Int = dep.shared()\n",
        |first, second| {
            let mut arguments = common_and_jvm(first, second);
            arguments.extend([
                "-classpath".to_string(),
                text(&library),
                format!("-Xfragment-dependency=common:{}", text(&library)),
                "-Xseparate-kmp-compilation".to_string(),
            ]);
            arguments
        },
    );
    if common_session_lacks_the_standard_library() {
        expect_common_session_without_the_standard_library(
            &compiled,
            &[("First.kt", 2, 19, "Int"), ("First.kt", 2, 29, "shared")],
        );
    } else {
        assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
        assert_eq!(compiled.krusty, compiled.kotlinc);
    }
}

/// A friend path also cannot introduce a JVM classpath root.
#[test]
fn an_unindexed_friend_dependency_is_unresolved_as_in_kotlinc() {
    let library = dependency_library();
    for flag in ["-Xfragment-dependency", "-Xfragment-friend-dependency"] {
        let compiled = compile_sources(
            "package p\nfun fromCommon(): Int = dep.hidden()\n",
            "package p\nfun fromJvm(): Int = 1\n",
            |first, second| {
                let mut arguments = common_and_jvm(first, second);
                arguments.push(format!("{flag}=common:{}", text(&library)));
                arguments.push("-Xseparate-kmp-compilation".to_string());
                arguments
            },
        );
        if common_session_lacks_the_standard_library() {
            expect_common_session_without_the_standard_library(
                &compiled,
                &[("First.kt", 2, 19, "Int"), ("First.kt", 2, 25, "dep")],
            );
        } else {
            assert_eq!(compiled.krusty, compiled.kotlinc, "{flag}");
        }
    }
}

/// A fragment dependency absent from the compilation classpath stays unresolved even when a
/// middle fragment declares it.
#[test]
fn an_unindexed_middle_fragment_dependency_is_unresolved_as_in_kotlinc() {
    let library = dependency_library();
    let compiled = compile_sources(
        "package p\nfun fromCommon(): Int = dep.shared()\n",
        "package p\nfun fromJvm(): Int = dep.shared()\n",
        |first, second| {
            vec![
                "-Xmulti-platform".to_string(),
                "-Xseparate-kmp-compilation".to_string(),
                "-Xfragments=common,middle,jvm".to_string(),
                format!("-Xfragment-sources=common:{first}"),
                format!("-Xfragment-sources=jvm:{second}"),
                "-Xfragment-refines=middle:common".to_string(),
                "-Xfragment-refines=jvm:middle".to_string(),
                format!("-Xfragment-dependency=middle:{}", text(&library)),
            ]
        },
    );
    if common_session_lacks_the_standard_library() {
        expect_common_session_without_the_standard_library(
            &compiled,
            &[
                ("First.kt", 2, 19, "Int"),
                ("First.kt", 2, 25, "dep"),
                ("Second.kt", 2, 22, "dep"),
            ],
        );
        return;
    }
    assert_eq!(compiled.kotlinc.0, 1, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn a_context_property_expect_has_no_default_accessor_storage() {
    let compiled = compile_sources(
        "context(value: String)\nexpect val text: String\nfun read() = with(\"O\"){ text }\n",
        "context(value: String)\nactual val text: String get() = value\nfun box() = read() + with(\"K\"){ text }\n",
        |common, platform| {
            vec![
                "-Xmulti-platform".to_string(),
                "-Xfragments=common,jvm".to_string(),
                format!("-Xfragment-sources=common:{common}"),
                format!("-Xfragment-sources=jvm:{platform}"),
                "-Xfragment-refines=jvm:common".to_string(),
            ]
        },
    );
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "krusty: {}", compiled.krusty.1);
    assert_eq!(compiled.krusty.2, compiled.kotlinc.2);
}

#[test]
fn annotation_applications_report_deprecation_in_the_using_scope() {
    let annotated = "package p\n@Old fun tagged() {}\n@Suppress(\"DEPRECATION_ERROR\")\n@Old fun suppressed() {}\n";
    let declarations = "package p\n@Deprecated(\"use replacement\", level = DeprecationLevel.ERROR)\nannotation class Old\n";
    let compiled = compile_sources(annotated, declarations, |_, _| {
        vec!["-Xrender-internal-diagnostic-names".to_string()]
    });
    assert_eq!(compiled.kotlinc.0, 1, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.kotlinc.1.matches("[DEPRECATION_ERROR]").count(), 1);
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn file_suppression_applies_to_the_file_annotation_and_declaration_uses() {
    let source = r#"@file:Old
@file:Suppress("DEPRECATION_ERROR")
package p
@Old fun tagged() {}
"#;
    let declarations = r#"package p
@Target(AnnotationTarget.FILE, AnnotationTarget.FUNCTION)
@Deprecated("use replacement", level = DeprecationLevel.ERROR)
annotation class Old
"#;
    let compiled = compile_sources(source, declarations, |_, _| {
        vec!["-Xrender-internal-diagnostic-names".to_string()]
    });
    assert_eq!(compiled.kotlinc.0, 0, "{}", compiled.kotlinc.1);
    assert_eq!(compiled.krusty.0, 0, "{}", compiled.krusty.1);
    assert_eq!(compiled.krusty.1, compiled.kotlinc.1);
}

#[test]
fn a_common_subclass_cannot_name_an_actual_only_nested_class() {
    let compiled = compile_sources(
        "package p\nexpect open class A()\nclass C : A() { fun leaked(): PlatformOnly? = null }\n",
        "package p\nactual open class A { class PlatformOnly }\n",
        common_and_jvm,
    );
    assert_eq!(
        compiled.kotlinc,
        (
            1,
            concat!(
                "<work>/First.kt:3:31: error: unresolved reference 'PlatformOnly'.\n",
                "class C : A() { fun leaked(): PlatformOnly? = null }\n",
                "                              ^^^^^^^^^^^^\n",
            )
            .to_owned(),
            Vec::new(),
        ),
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn common_reads_of_alias_actualized_expect_properties_match_kotlinc() {
    let source = include_str!("box_regressions/multimodule/actualizedExpectPropertyReads.kt");
    let modules =
        krusty::conformance::split_modules(source).expect("the fixture declares its fragments");
    let [common, platform] = modules.as_slice() else {
        panic!("the fixture has one common and one platform fragment");
    };
    let compiled = compile_sources(&common.files[0].1, &platform.files[0].1, |first, second| {
        let mut arguments = common_and_jvm(first, second);
        arguments.push("-Xexpect-actual-classes".into());
        arguments
    });
    assert_eq!(compiled.kotlinc.0, 0, "kotlinc: {}", compiled.kotlinc.1);
    assert_eq!(
        (compiled.krusty.0, &compiled.krusty.2),
        (compiled.kotlinc.0, &compiled.kotlinc.2)
    );
}

fn assert_classifier_diagnostics(compiled: Compiled, expected: &[common::CompilerError]) {
    let code = i32::from(!expected.is_empty());
    assert_eq!(compiled.kotlinc.0, code, "{}", compiled.kotlinc.1);
    assert_eq!(common::compiler_errors(&compiled.kotlinc.1), expected);
    assert_eq!(compiled.krusty.0, code, "{}", compiled.krusty.1);
    assert_eq!(compiled.krusty.1, compiled.kotlinc.1);
}

#[test]
fn retained_classifier_rejects_mixed_function_supertypes() {
    let source = r#"interface Plain : () -> Unit
interface Suspended : suspend (Int) -> Unit
interface MixedInterface : Plain, Suspended

abstract class PlainBase : Plain
abstract class MixedSuperclass : PlainBase(), Suspended

typealias PlainAlias = Plain
interface MixedAlias : PlainAlias, Suspended

fun declarations() {
    abstract class LocalPlain : Plain
    abstract class MixedLocal : LocalPlain(), Suspended
}
interface Unrelated
interface MixedWithUnrelated : Unrelated, MixedInterface
"#;
    let control = r#"interface PlainFirst : () -> Unit
interface PlainSecond : (Int) -> Unit
interface AllPlain : PlainFirst, PlainSecond

interface SuspendFirst : suspend () -> Unit
interface SuspendSecond : suspend (Int) -> Unit
interface AllSuspend : SuspendFirst, SuspendSecond
"#;
    let arguments = |_: &str, _: &str| vec!["-Xrender-internal-diagnostic-names".to_string()];
    let expected = [(3, 28), (6, 34), (9, 24), (13, 33), (16, 32)].map(|(line, column)| common::CompilerError {
        file: "First.kt".to_string(),
        line,
        column,
        message: "[MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES] Mixing suspend and non-suspend supertypes is not allowed.".to_string(),
    });
    assert_classifier_diagnostics(compile_sources(source, "", arguments), &expected);
    assert_classifier_diagnostics(compile_sources(control, "", arguments), &[]);
}

#[test]
fn retained_classifier_requires_else_on_common_expect_sealed_subjects() {
    let declarations = "expect sealed class Token()\nclass Common : Token()\n";
    let common = format!(
        "{declarations}\n{}",
        r#"fun expression(token: Token): String = when (token) {
    is Common -> "OK"
}

fun statement(token: Token) {
    when (token) {
        is Common -> Unit
    }
}

fun <T : Token> bounded(token: T): String = when (token) {
    is Common -> "OK"
}

fun <T : Token> boundedStatement(token: T) {
    when (token) {
        is Common -> Unit
    }
}
"#
    );
    let platform = r#"actual typealias Token = PlatformToken
sealed class PlatformToken
class Platform : PlatformToken()

fun accepted(token: Token): String = when (token) {
    is Common -> "common"
    is Platform -> "platform"
}
"#;
    let arguments = |first: &str, second: &str| {
        let mut args = common_and_jvm(first, second);
        args.extend([
            "-Xexpect-actual-classes".to_string(),
            "-Xrender-internal-diagnostic-names".to_string(),
        ]);
        args
    };
    // A parameter bounded by the `expect sealed` class is not exhaustive either, but kotlinc does
    // not name the expectation there.
    let plain = "[NO_ELSE_IN_WHEN] 'when' expression must be exhaustive. Add an 'else' branch";
    let on_expect = format!(
        "{plain} ('when' with expect sealed subject cannot be exhaustive without else branch)."
    );
    let expected = [
        (4, 40, on_expect.clone()),
        (9, 5, on_expect),
        (14, 45, format!("{plain}.")),
    ]
    .map(|(line, column, message)| common::CompilerError {
        file: "First.kt".to_string(),
        line,
        column,
        message,
    });
    assert_classifier_diagnostics(compile_sources(&common, platform, arguments), &expected);
    assert_classifier_diagnostics(compile_sources(declarations, platform, arguments), &[]);
}

#[test]
fn retained_classifier_compares_enum_defaults_of_dependency_annotation_aliases() {
    let java = r#"public class Library {
    public enum Flag { FIRST, SECOND }
    public @interface Values {
        Flag value() default Flag.FIRST;
        Flag[] flags() default {Flag.FIRST, Flag.SECOND};
    }
    public @interface Value {
        Flag value() default Flag.FIRST;
    }
    public @interface ArrayValue {
        Flag[] flags() default {Flag.FIRST, Flag.SECOND};
    }
}"#;
    let (library, _) =
        common::javac_compile(&[("Library.java".to_string(), java.to_string())], &[])
            .expect("javac compiles the annotation dependency");
    let fragment_args = common_and_jvm_over(library.to_string_lossy().into_owned());
    let arguments = |first: &str, second: &str| {
        let mut args = fragment_args(first, second);
        args.extend([
            "-Xexpect-actual-classes".to_string(),
            "-Xrender-internal-diagnostic-names".to_string(),
        ]);
        args
    };
    let matching = r#"expect enum class Flag { FIRST, SECOND }
expect annotation class Matching(val value: Flag = Flag.FIRST, val flags: Array<Flag> = [Flag.FIRST, Flag.SECOND])
"#;
    let actual_matching = r#"actual typealias Flag = Library.Flag
actual typealias Matching = Library.Values
"#;
    let common = format!(
        "{matching}{}",
        r#"expect annotation class WrongValue(val value: Flag = Flag.SECOND)
expect annotation class WrongArray(val flags: Array<Flag> = [Flag.SECOND, Flag.FIRST])
"#,
    );
    let platform = format!(
        "{actual_matching}{}",
        r#"actual typealias WrongValue = Library.Value
actual typealias WrongArray = Library.ArrayValue
"#,
    );
    let expected = [(3, "value"), (4, "flags")].map(|(line, parameter)| common::CompilerError {
        file: "Second.kt".to_string(),
        line,
        column: 1,
        message: format!(
            "[ACTUAL_ANNOTATION_CONFLICTING_DEFAULT_ARGUMENT_VALUE] Parameter '{parameter}' has conflicting values in 'expect' and 'actual' annotations."
        ),
    });
    assert_classifier_diagnostics(compile_sources(&common, &platform, arguments), &expected);
    assert_classifier_diagnostics(compile_sources(matching, actual_matching, arguments), &[]);
}

#[test]
fn actual_typealias_to_another_alias_matches_the_reference_compiler() {
    let common_source = "expect class Direct\nexpect class ViaAlias\n";
    let platform_source = "class Plain\ntypealias PlainAlias = Plain\nactual typealias Direct = Plain\nactual typealias ViaAlias = PlainAlias\n";
    let compiled = compile_sources(common_source, platform_source, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.extend([
            "-Xrender-internal-diagnostic-names".into(),
            "-no-reflect".into(),
            "-no-stdlib".into(),
            "-classpath".into(),
            common::stdlib_jar()
                .into_os_string()
                .into_string()
                .expect("UTF-8 stdlib path"),
        ]);
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc emitted {output:?}");
    // `Direct` is the accepted control: only the alias-to-alias actual is reported.
    let errors = common::compiler_errors(stderr);
    assert_eq!(errors.len(), 1, "kotlinc: {stderr}");
    assert!(
        errors[0]
            .message
            .starts_with("[ACTUAL_TYPE_ALIAS_NOT_TO_CLASS]"),
        "kotlinc: {stderr}"
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}

#[test]
fn actual_typealias_arity_mismatches_match_the_reference_compiler() {
    let common_source =
        "expect class Generic<T>\nexpect class ViaAlias<T>\nexpect class Extra<T>\n";
    let platform_source = "class Plain\ntypealias PlainAlias = Plain\nclass Pair2<A, B>\nactual typealias Generic<T> = Plain\nactual typealias ViaAlias<T> = PlainAlias\nactual typealias Extra<T> = Pair2<T, Int>\n";
    let compiled = compile_sources(common_source, platform_source, |common, platform| {
        let mut arguments = common_and_jvm(common, platform);
        arguments.extend([
            "-Xrender-internal-diagnostic-names".into(),
            "-no-reflect".into(),
            "-no-stdlib".into(),
            "-classpath".into(),
            common::stdlib_jar()
                .into_os_string()
                .into_string()
                .expect("UTF-8 stdlib path"),
        ]);
        arguments
    });
    let (code, stderr, output) = &compiled.kotlinc;
    assert_eq!(*code, 1, "kotlinc: {stderr}");
    assert!(output.is_empty(), "kotlinc emitted {output:?}");
    let errors = common::compiler_errors(stderr);
    let codes = errors
        .iter()
        .map(|error| {
            error
                .message
                .split(']')
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            "[ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION",
            "[EXPECT_ACTUAL_INCOMPATIBLE_CLASS_TYPE_PARAMETER_COUNT",
            "[ACTUAL_TYPE_ALIAS_NOT_TO_CLASS",
            "[ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION",
            "[EXPECT_ACTUAL_INCOMPATIBLE_CLASS_TYPE_PARAMETER_COUNT",
            "[ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION",
            "[EXPECT_ACTUAL_INCOMPATIBLE_CLASS_TYPE_PARAMETER_COUNT",
        ],
        "kotlinc: {stderr}"
    );
    assert_eq!(compiled.krusty, compiled.kotlinc);
}
