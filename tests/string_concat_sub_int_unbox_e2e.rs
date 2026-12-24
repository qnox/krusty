//! Full-class byte identity for string templates and concatenations unboxing generic or
//! erased `Byte` / `Short` values directly to `int` (`Number.intValue()I`).

use super::common;

const SOURCE: &str = r#"
class Box<T>(var value: T) {
    operator fun get(index: Int): T = value
}

fun sbByte(box: Box<Byte>): String = "x=${box[0]}"
fun sbShort(box: Box<Short>): String = "x=${box[0]}"
fun voByte(box: Box<Byte>): String = "${box[0]}"
fun voShort(box: Box<Short>): String = "${box[0]}"
fun listByte(items: List<Byte>): String = "x=${items[0]}"
fun listShort(items: List<Short>): String = "x=${items[0]}"
fun bangByte(value: Byte?): String = "x=${value!!}"
fun bangShort(value: Short?): String = "x=${value!!}"
fun arrayByte(items: Array<Byte>): String = "x=${items[0]}"
fun arrayShort(items: Array<Short>): String = "x=${items[0]}"
fun castByte(value: Any): String = "x=${value as Byte}"
fun castShort(value: Any): String = "x=${value as Short}"
fun ifByte(flag: Boolean, box: Box<Byte>, fallback: Byte): String =
    "x=${if (flag) box[0] else fallback}"
fun ifShort(flag: Boolean, box: Box<Short>, fallback: Short): String =
    "x=${if (flag) box[0] else fallback}"

fun box(): String {
    val b = Box<Byte>(7)
    val s = Box<Short>(13)
    if (sbByte(b) != "x=7" || voByte(b) != "7") return "byte-box"
    if (sbShort(s) != "x=13" || voShort(s) != "13") return "short-box"
    if (listByte(listOf(7)) != "x=7" || listShort(listOf(13)) != "x=13") return "list"
    if (bangByte(7) != "x=7" || bangShort(13) != "x=13") return "bang"
    if (arrayByte(arrayOf(7)) != "x=7" || arrayShort(arrayOf(13)) != "x=13") return "array"
    if (castByte(7.toByte()) != "x=7" || castShort(13.toShort()) != "x=13") return "cast"
    if (ifByte(true, b, 1) != "x=7" || ifByte(false, b, 1) != "x=1") return "if-byte"
    if (ifShort(true, s, 2) != "x=13" || ifShort(false, s, 2) != "x=2") return "if-short"
    return "OK"
}
"#;

const INDY_SOURCE: &str = r#"
class Box<T>(var value: T) {
    operator fun get(index: Int): T = value
}

fun sbByte(box: Box<Byte>): String = "x=${box[0]}"
fun sbShort(box: Box<Short>): String = "x=${box[0]}"
fun voByte(box: Box<Byte>): String = "${box[0]}"
fun voShort(box: Box<Short>): String = "${box[0]}"
fun listByte(items: List<Byte>): String = "x=${items[0]}"
fun listShort(items: List<Short>): String = "x=${items[0]}"
fun ifByte(flag: Boolean, box: Box<Byte>, fallback: Byte): String =
    "x=${if (flag) box[0] else fallback}"
fun ifShort(flag: Boolean, box: Box<Short>, fallback: Short): String =
    "x=${if (flag) box[0] else fallback}"
"#;

fn assert_matches_kotlinc(stem: &str, src: &str, classes: &[&str], jvm_target: &str) {
    for class in classes {
        let Some(compared) =
            common::compare_with_kotlinc_plugin_jdk(stem, src, class, jvm_target, &[])
        else {
            eprintln!("skip (kotlinc unavailable for target {jvm_target})");
            return;
        };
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
        INDY_SOURCE,
        &["SubIntConcatIndyKt", "Box"],
        "17",
    );
}
