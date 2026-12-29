//! kotlinc keeps the temporary of a platform value's `checkNotNullExpressionValue` when the call's
//! operands contain a written or smart cast on a different line than the call: the cast's line row
//! sits between the store and the first load, so the pair does not fold into a `dup`.

use super::common;

#[test]
fn platform_check_keeps_its_temporary_over_a_cast_on_another_line_like_kotlinc() {
    const SRC: &str = r#"fun written(s: Any): List<String> =
    java.util.Collections.unmodifiableList(
        listOf(s as String)
    )

fun smartInArgument(s: String?): List<String> {
    if (s == null) return emptyList()
    return java.util.Collections.unmodifiableList(
        listOf(s)
    )
}

fun smartInBranch(s: Any): List<String> =
    java.util.Collections.unmodifiableList(
        if (s is String) listOf(s) else emptyList()
    )

fun castInSecondLine(s: Any, t: Any): String =
    java.lang.String.valueOf(
        t.hashCode() +
        2 +
        (s as String).length +
        3
    )

fun castOnTheCallLine(s: Any): List<String> =
    java.util.Collections.unmodifiableList(listOf(s as String))

fun noCast(): List<String> =
    java.util.Collections.unmodifiableList(
        listOf("a")
    )

fun assertedNotCast(s: String?): List<String> =
    java.util.Collections.unmodifiableList(
        listOf(s!!)
    )

fun castInMapLambda(s: Any): String = java.lang.String.valueOf(
    listOf(1).map {
        s as String
    }
)

fun castInLetLambda(s: Any): String = java.lang.String.valueOf(s
    .let { it as String }
    .length
)
"#;
    let classes = common::classes_against_kotlinc_module(&[("PlatformCheckCastLine.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
