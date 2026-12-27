//! Full-class byte identity for string templates and concatenations unboxing generic or
//! erased `Byte` / `Short` values directly to `int` (`Number.intValue()I`).

use super::common;

const SOURCE: &str = include_str!("box_regressions/subIntTemplateUnbox.kt");

// Declaration-only negative controls for concrete `Byte`/`Short` wrappers at `-jvm-target 1.8`.
// Under `-jvm-target 17`, kotlinc passes boxed wrappers directly to `StringConcatFactory`
// without unboxing (`(Ljava/lang/Byte;)`), which is separate from `StringBuilder`/`valueOf`.
const JVM8_WRAPPER_CONTROLS: &str = r#"
fun bangByte(value: Byte?): String = "x=${value!!}"
fun bangShort(value: Short?): String = "x=${value!!}"
fun arrayByte(items: Array<Byte>): String = "x=${items[0]}"
fun arrayShort(items: Array<Short>): String = "x=${items[0]}"
fun castByte(value: Any): String = "x=${value as Byte}"
fun castShort(value: Any): String = "x=${value as Short}"
"#;

fn assert_matches_kotlinc(stem: &str, src: &str, classes: &[&str], jvm_target: &str) {
    for class in classes {
        let compared = common::compare_with_kotlinc_plugin_jdk(stem, src, class, jvm_target, &[])
            .expect("the reference kotlinc is provisioned");
        assert!(
            compared.krusty_bytes == compared.reference_bytes,
            "{class} differs from kotlinc at -jvm-target {jvm_target}\n--- krusty ---\n{}\n--- kotlinc ---\n{}",
            compared.krusty,
            compared.reference
        );
    }
}

#[test]
fn string_builder_and_value_of_sub_int_unbox_match_kotlinc() {
    assert_matches_kotlinc("SubIntConcat", SOURCE, &["SubIntConcatKt", "Box"], "1.8");
    assert_matches_kotlinc(
        "SubIntConcatWrappers",
        JVM8_WRAPPER_CONTROLS,
        &["SubIntConcatWrappersKt"],
        "1.8",
    );

    let classes =
        common::compile_in_process_metadata_cp(SOURCE, "SubIntConcat", &[common::stdlib_jar()])
            .expect("compile SubIntConcat");
    let result =
        common::run_box(&classes, "SubIntConcatKt", &[common::stdlib_jar()]).expect("run box");
    assert_eq!(result, "OK");
}

#[test]
fn jvm17_value_of_and_erased_indy_sub_int_templates_match_kotlinc() {
    assert_matches_kotlinc(
        "SubIntConcatIndy",
        SOURCE,
        &["SubIntConcatIndyKt", "Box"],
        "17",
    );
}
