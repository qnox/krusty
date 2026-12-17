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
