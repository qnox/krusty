//! Inline frame debug markers (`$i$f$<callee>` and `$i$a$-<callee>[$default]-<lambda>`) carry
//! the callee's realized JVM name: value-class mangling, `-impl`, `@JvmName`, and internal
//! module suffixes.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn inline_frame_markers_use_realized_jvm_names_across_files() {
    assert_module_matches_kotlinc(&[
        (
            "Lib.kt",
            "package frames\n\
             \n\
             @JvmInline\n\
             value class Z(val int: Int)\n\
             \n\
             inline fun <R> withZ(x: Z, fn: (Z) -> R): R = fn(x)\n\
             inline fun <R> withDefZ(fn: (Z) -> R, x: Z = Z(42)): R = fn(x)\n\
             \n\
             @JvmName(\"renamedInline\")\n\
             inline fun srcInline(fn: () -> Int): Int = fn()\n\
             \n\
             class HostClass {\n\
             \x20   internal inline fun privWork(fn: () -> Int): Int = fn()\n\
             \x20   @PublishedApi internal inline fun pubApiWork(fn: () -> Int): Int = fn()\n\
             }\n\
             \n\
             @JvmInline\n\
             value class ValueHost(val v: Int) {\n\
             \x20   inline fun run(fn: (Int) -> Int): Int = fn(v)\n\
             }\n",
        ),
        (
            "Main.kt",
            "package frames\n\
             \n\
             fun testZ(): Int = withZ(Z(1)) { it.int }\n\
             fun testDefZ(): Int = withDefZ({ Z(it.int + 1) }).int\n\
             fun testJvmName(): Int = srcInline { 2 }\n\
             fun testInternal(h: HostClass): Int = h.privWork { 3 }\n\
             fun testPublishedApi(h: HostClass): Int = h.pubApiWork { 4 }\n\
             fun testValueMember(h: ValueHost): Int = h.run { it }\n",
        ),
    ]);
}
