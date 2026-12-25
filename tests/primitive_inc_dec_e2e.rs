use super::common;

#[test]
fn primitive_inc_and_dec_across_types_match_kotlinc() {
    let source = r#"
fun decByte(x: Byte): Byte = x.dec()
fun decShort(x: Short): Short = x.dec()
fun decChar(x: Char): Char = x.dec()
fun decInt(x: Int): Int = x.dec()
fun decLong(x: Long): Long = x.dec()
fun decFloat(x: Float): Float = x.dec()
fun decDouble(x: Double): Double = x.dec()

fun incByte(x: Byte): Byte = x.inc()
fun incShort(x: Short): Short = x.inc()
fun incChar(x: Char): Char = x.inc()
fun incInt(x: Int): Int = x.inc()
fun incLong(x: Long): Long = x.inc()
fun incFloat(x: Float): Float = x.inc()
fun incDouble(x: Double): Double = x.inc()

fun nullableDecs(b: Byte?, s: Short?, c: Char?, i: Int?, l: Long?, f: Float?, d: Double?): String {
    var result = ""
    if (b != null) result += b.dec()
    if (s != null) result += s.dec()
    if (c != null) result += c.dec()
    if (i != null) result += i!!.dec()
    if (l != null) result += l.dec()
    if (f != null) result += f.dec()
    if (d != null) result += d.dec()
    return result
}

fun box(): String {
    val direct = "${decByte(2)},${decShort(3)},${decChar('b')},${decInt(4)},${decLong(5L)},${decFloat(6.0f)},${decDouble(7.0)}"
    val incs = "${incByte(0)},${incShort(1)},${incChar('a')},${incInt(2)},${incLong(3L)},${incFloat(4.0f)},${incDouble(5.0)}"
    val nullables = nullableDecs(2, 3, 'b', 4, 5L, 6.0f, 7.0)
    return if (
        direct == "1,2,a,3,4,5.0,6.0" &&
        incs == "1,2,b,3,4,5.0,6.0" &&
        nullables == "12a345.06.0"
    ) {
        "OK"
    } else {
        "$direct|$incs|$nullables"
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("PrimitiveIncDec.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "PrimitiveIncDec");
}
