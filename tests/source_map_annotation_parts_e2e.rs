//! A class whose source map outgrows one `CONSTANT_Utf8` entry (65535 bytes). Every inlined call
//! adds mapped lines, so a large generated client easily gets there. The map's
//! `@SourceDebugExtension` copy is then a string array of several parts, as kotlinc writes it; a
//! single oversized entry wrapped its 16-bit length and left a constant pool no JVM can read.
use super::common;

fn source() -> String {
    let mut source = String::from(
        "inline fun step(x: Int): Int {\n    val y = x + 1\n    return y\n}\nclass Client {\n",
    );
    for function in 0..100 {
        source.push_str(&format!(
            "    fun f{function}(x: Int): Int {{\n        var r = x\n"
        ));
        for _ in 0..60 {
            source.push_str("        r = step(r)\n");
        }
        source.push_str("        return r\n    }\n");
    }
    source.push_str("}\nfun box(): String = if (Client().f99(0) == 60) \"OK\" else \"fail\"\n");
    source
}

#[test]
fn a_source_map_longer_than_one_utf8_entry_is_written_in_parts() {
    common::expect_box_same_as_kotlinc(&source(), "SourceMapAnnotationParts");
}

#[test]
fn a_source_map_keeps_inline_lines_past_the_classfile_line_number_limit() {
    let source = format!(
        "inline fun step(x: Int): Int {{\n    val incremented = x + 1\n    return incremented\n}}\n{}\
         class Client {{\n\
         \x20   fun first(): Int = step(1)\n\
         \x20   fun second(): Int = step(2)\n\
         \x20   fun third(): Int = step(3)\n\
         \x20   fun fourth(): Int = step(4)\n\
         }}\n",
        "\n".repeat(65_522)
    );
    let classes = common::classes_against_kotlinc_module(&[("SmapOverflow.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn copying_many_method_maps_can_cross_the_classfile_line_number_limit() {
    use std::fmt::Write as _;

    let mut source = String::from(
        "inline fun step(x: Int): Int {\n    val incremented = x + 1\n    return incremented\n}\n",
    );
    source.push_str(&"\n".repeat(65_490));
    source.push_str("class Client {\n");
    for method in 0..20 {
        writeln!(source, "    fun f{method}(): Int = step({method})").unwrap();
    }
    source.push_str("}\n");

    let classes = common::classes_against_kotlinc_module(&[("ClassSmapOverflow.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
