// WITH_STDLIB
fun boxedInt(b: Int?): String = "i" + b
fun boxedLong(b: Long?): String = "l" + b
fun boxedBoolean(b: Boolean?): String = "b" + b
fun boxedChar(b: Char?): String = "c" + b
fun boxedDouble(b: Double?): String = "d" + b
fun primitiveInt(b: Int): String = "p" + b
fun anything(b: Any?): String = "a" + b

fun int(v: Any?): String = if (v is Int) boxedInt(v) else "x"
fun long(v: Any?): String = if (v is Long) boxedLong(v) else "x"
fun boolean(v: Any?): String = if (v is Boolean) boxedBoolean(v) else "x"
fun char(v: Any?): String = if (v is Char) boxedChar(v) else "x"
fun double(v: Any?): String = if (v is Double) boxedDouble(v) else "x"
fun primitive(v: Any?): String = if (v is Int) primitiveInt(v) else "x"
fun any(v: Any?): String = if (v is Int) anything(v) else "x"
fun widened(v: Any?): String = if (v is Int) boxedLong(v.toLong()) else "x"

fun box(): String {
    val got = listOf(
        int(1), long(2L), boolean(true), char('c'), double(1.5), primitive(3), any(4), widened(5),
        int("s"),
    ).joinToString(",")
    return if (got == "i1,l2,btrue,cc,d1.5,p3,a4,l5,x") "OK" else got
}
