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
