//! Bytecode parity against kotlinc for `@InlineOnly` arguments evaluated in place.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inPlaceInlineOnlyArguments.kt");

#[test]
fn in_place_inline_only_arguments_match_kotlinc_bytes() {
    let classes =
        common::classes_against_kotlinc_module(&[("InPlaceInlineOnlyArguments.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn class_const_in_inline_only_call_matches_kotlinc_bytes() {
    let source = r#"
fun appendClass(sb: StringBuilder) {
    sb.appendLine(java.lang.String::class.java)
}

fun box(): String {
    val sb = StringBuilder()
    appendClass(sb)
    return if (sb.toString().contains("java.lang.String")) "OK" else "Fail"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("ClassConstInlineOnly.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn enum_value_of_in_inline_only_calls_matches_kotlinc_bytes() {
    let source = r#"
enum class Choice {
    ALPHA,
    BETA,
}

inline fun <reified T : Enum<T>> appendEnumValueOf(sb: StringBuilder) {
    sb.appendLine(enumValueOf<T>("ALPHA"))
}

fun box(): String {
    val sb = StringBuilder()
    sb.appendLine(enumValueOf<Choice>("ALPHA"))
    appendEnumValueOf<Choice>(sb)
    return if (sb.toString() == "ALPHA\nALPHA\n") "OK" else "Fail"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("EnumValueOfInlineOnly.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
