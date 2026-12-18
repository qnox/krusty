//! Reified `T::class` marks no line at its start (leaving it to the consumer or `.java`
//! intrinsic), and static setter calls mark at their dispatch after evaluating `value`, whereas
//! direct `putstatic` field writes mark before evaluating `value`.

use super::common;

#[test]
fn portable_reified_kclass_and_static_setter_line_numbers_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "ReifiedKClassLineNumbers.kt",
        include_str!("box_regressions/reifiedKClassLineNumbers.kt"),
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn jvm_reified_kclass_and_static_field_writes_match_kotlinc() {
    let source = r#"
import kotlin.reflect.KClass

var topVar: KClass<*>? = null
@JvmField var fieldTop: KClass<*>? = null
var sinkK: KClass<*>? = null
private var privSink: KClass<*>? = null
var sinkJ: Class<*>? = null

inline fun <reified T> asKClass(): KClass<*> = T::class

inline fun <reified T> assignKClass() {
    sinkK = T::class
}

private inline fun <reified T> assignPrivateKClass() {
    privSink = T::class
}

fun caller(): String {
    assignKClass<String>()
    assignPrivateKClass<String>()
    topVar =
        String::class
    fieldTop =
        String::class
    sinkJ =
        String::class.java
    return "${asKClass<String>().simpleName}:${privSink?.simpleName}:${sinkJ?.simpleName}"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("JvmReifiedLines.kt", source)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
