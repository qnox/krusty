//! Arithmetic, comparisons and updates over Java fields declared as boxes of scalars.

use super::common;

const NULL_MARKED: &str = "package org.jspecify.annotations;\n\
    import java.lang.annotation.*;\n\
    @Retention(RetentionPolicy.RUNTIME)\n\
    @Target({ElementType.PACKAGE, ElementType.TYPE})\n\
    public @interface NullMarked {}\n";

const COUNTS: &str = "@org.jspecify.annotations.NullMarked\n\
    public class Counts {\n\
    \x20   public Integer count = Integer.valueOf(1);\n\
    \x20   public Long total = Long.valueOf(2);\n\
    \x20   public Double ratio = Double.valueOf(1.5);\n\
    }\n";

const USE: &str = r#"
fun box(): String {
    val counts = Counts()
    if (!(counts.ratio > 1.0)) return "ratio"
    if (!(0 < counts.count)) return "count"
    if (counts.total + counts.count != 3L) return "sum"
    val kept: Int? = counts.count
    if (kept != 1) return "kept"
    counts.count += 2
    counts.total += counts.count
    counts.count++
    if (counts.count != 4 || counts.total != 5L) return "update"
    return "OK"
}
"#;

#[test]
fn every_use_of_a_boxed_java_field_reads_its_scalar() {
    let out = common::java_interop_box(
        "boxed_java_field_uses",
        &[
            ("org/jspecify/annotations/NullMarked.java", NULL_MARKED),
            ("Counts.java", COUNTS),
        ],
        USE,
    );
    assert_eq!(out, "OK");
}
