//! A Kotlin type reference that names a mapped JDK class (`java.lang.Enum`, `java.lang.String`,
//! `java.lang.Number`) is the ordinary Java class, as kotlinc resolves it:
//! it keeps every member the JDK declares under the JDK's own names, while the Kotlin builtin
//! spelling keeps its Kotlin scope.

use super::common;

const SOURCE: &str = include_str!("box_regressions/explicitPlatformClassMembers.kt");

#[test]
fn explicit_platform_class_members_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("ExplicitPlatformClassMembers.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn explicit_platform_class_members_run() {
    common::expect_box_ok_files_with_stdlib(
        &[("ExplicitPlatformClassMembers.kt", SOURCE)],
        "ExplicitPlatformClassMembers",
    );
}

/// The Kotlin-only members are absent from the explicit Java classes, exactly as kotlinc reports.
#[test]
fn kotlin_only_members_are_unresolved_on_explicit_platform_classes() {
    const SOURCE: &str = r#"fun use(c: Any, s: Any, n: Any) {
    (c as java.lang.CharSequence)[0]
    (c as java.lang.CharSequence).length
    (s as java.lang.String).charAt(0)
    (s as java.lang.String).length()
    (n as java.lang.Number).toInt()
}
"#;
    common::assert_named_error_blocks_match_kotlinc(&[("Members.kt", SOURCE)]);
}

/// An explicit `java.lang.Throwable` is not a `kotlin.Throwable`, so it cannot be caught.
#[test]
fn an_explicit_java_throwable_cannot_be_caught() {
    const SOURCE: &str =
        "fun use() {\n    try {\n    } catch (e: java.lang.Throwable) {\n    }\n}\n";
    common::assert_named_error_blocks_match_kotlinc(&[("CatchJavaThrowable.kt", SOURCE)]);
}

/// A written reference to a platform class that Kotlin maps to its own class is a warning at the
/// reference, in a signature, a cast, a local, a type argument and a bound.
#[test]
fn explicit_platform_class_references_warn_like_kotlinc() {
    const SOURCE: &str = r#"fun use(o: Any, n: java.lang.Number?, list: List<java.lang.String>) {
    o as java.lang.String
    val e: java.lang.Enum<*>? = null
    val c: java.lang.CharSequence? = null
    val t: java.lang.Throwable? = null
    val cmp: java.lang.Comparable<String>? = null
    val cl: java.lang.Cloneable? = null
    val a: java.lang.annotation.Annotation? = null
    val k: java.lang.Object? = null
}

class Holder<T : java.lang.Number>
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("PlatformClassReferences.kt", SOURCE)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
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
    let krusty = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let expected = render(&common::compiler_warnings(&result.reference_stderr));
    assert!(!expected.is_empty(), "kotlinc reported no warning");
    assert_eq!(
        render(&common::compiler_warnings(&krusty)),
        expected,
        "krusty's complete warnings against kotlinc\n{}",
        result.reference_stderr
    );
}
