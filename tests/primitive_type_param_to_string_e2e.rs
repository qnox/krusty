//! `toString()` on a non-null type parameter with a signed JVM primitive upper bound (`T : Int`,
//! `T & Any`) dispatches to `<Wrapper>.toString()` after boxing (or preserving) the wrapper
//! reference, whereas concrete primitives and nullable receivers keep `String.valueOf`.

use super::common;

const SOURCE: &str = r#"
@JvmInline
value class ZInt<T : Int>(val v: T) {
    fun direct(): String = v.toString()
    fun template(): String = "$v"
    fun plus(): String = "a=$v"
    fun multiline(): String =
        v
            .toString()
}

@JvmInline
value class ZLong<T : Long>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZShort<T : Short>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZByte<T : Byte>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZBool<T : Boolean>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZChar<T : Char>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZFloat<T : Float>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZDouble<T : Double>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class PlainInt(val v: Int) {
    fun direct(): String = v.toString()
}

@JvmInline
value class ZNull<T : Int?>(val v: T) {
    fun direct(): String = v.toString()
}

@JvmInline
value class Str(val s: String)

@JvmInline
value class Host<T : Int>(val xx: T) {
    inline fun <R> withDefaultStr(fn: (Str) -> R, x: Str = Str(xx.toString())): R = fn(x)
}

fun <T : Int> genericFn(x: T): String = x.toString()
fun <T : Int?> genericNullFn(x: T): String = x.toString()
fun <T : Int> genericSmartCast(x: T?): String {
    if (x == null) return "null"
    return x.toString()
}
fun <T : Int> localT(x: T): String {
    val a: T = x
    return a.toString()
}
fun <T : Int> localInt(x: T): String {
    val a: Int = x
    return a.toString()
}
fun <T : Int> multiline(x: T): String {
    return x
        .toString()
}

fun box(): String {
    val z = ZInt(1)
    if (z.direct() != "1" || z.template() != "1" || z.plus() != "a=1" || z.multiline() != "1") return "zint"
    if (ZLong(2L).direct() != "2") return "zlong"
    if (ZShort(3.toShort()).direct() != "3") return "zshort"
    if (ZByte(4.toByte()).direct() != "4") return "zbyte"
    if (ZBool(true).direct() != "true") return "zbool"
    if (ZChar('a').direct() != "a") return "zchar"
    if (ZFloat(1.5f).direct() != "1.5") return "zfloat"
    if (ZDouble(2.5).direct() != "2.5") return "zdouble"
    if (PlainInt(5).direct() != "5") return "plain"
    if (ZNull<Int?>(null).direct() != "null") return "znull"
    if (Host(6).withDefaultStr({ it.s }) != "6") return "host"
    if (genericFn(7) != "7") return "fn"
    if (genericNullFn(null) != "null") return "nullfn"
    if (genericSmartCast(9) != "9" || genericSmartCast<Int>(null) != "null") return "smart"
    if (localT(11) != "11" || localInt(12) != "12") return "local"
    if (multiline(13) != "13") return "multiline"
    return "OK"
}
"#;

#[test]
fn primitive_type_param_to_string_matches_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Main.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
