OPTIONAL_JVM_INLINE_ANNOTATION
value class Box(val v: Int) {
    fun mem(a: Int, b: Long): String = "${v}_${a}_${b}"
}
fun Box.extBox(a: Int, b: Long): String = "${v}_${a}_${b}"
fun Box?.extBoxNull(a: Int, b: Long): String = "${this?.v}_${a}_${b}"
fun <T> T.extGen(a: Int, b: Long): String = "${this}_${a}_${b}"
fun Any.extAny(a: Int, b: Long): String = "${this}_${a}_${b}"
fun takeAny3(a: Any?, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeInt3(a: Int, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeUInt3(a: UInt, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeBoxNull3(a: Box?, b: Long, c: Int): String = "${a?.v}_${b}_${c}"
fun <T> id(x: T): T = x
fun mkUnit(): Unit {}
fun mkBox(): Box = Box(5)
fun mkUInt(): UInt = 5u

fun runAll(anyInt: Any, anyUInt: Any, text: String): String {
    val s1 = Unit.extGen(b = { 2L }(), a = { 1 }())
    val s2 = mkUnit().extGen(b = { 2L }(), a = { 1 }())
    val u = 5u
    val s3 = u.extGen(b = { 2L }(), a = { 1 }())
    val s4 = 5u.extGen(b = { 2L }(), a = { 1 }())
    val s5 = mkUInt().extGen(b = { 2L }(), a = { 1 }())
    val bx = Box(5)
    val s6 = bx.mem(b = { 2L }(), a = { 1 }())
    val s7 = mkBox().mem(b = { 2L }(), a = { 1 }())
    val s8 = bx.extBox(b = { 2L }(), a = { 1 }())
    val s9 = mkBox().extBox(b = { 2L }(), a = { 1 }())
    val s10 = bx.extAny(b = { 2L }(), a = { 1 }())
    val s11 = mkBox().extAny(b = { 2L }(), a = { 1 }())
    val s12 = bx.extBoxNull(b = { 2L }(), a = { 1 }())
    val s13 = mkBox().extBoxNull(b = { 2L }(), a = { 1 }())
    val s14 = takeAny3(b = { 2L }(), a = mkBox(), c = { 3 }())
    val s15 = takeBoxNull3(b = { 2L }(), a = mkBox(), c = { 3 }())
    val s16 = takeAny3(b = { 2L }(), a = id("hello"), c = { 3 }())
    val s17 = if (anyInt is Int) takeInt3(b = { 2L }(), a = anyInt, c = { 3 }()) else "no"
    val s18 = if (anyUInt is UInt) takeUInt3(b = { 2L }(), a = anyUInt, c = { 3 }()) else "no"
    val s19 = takeAny3(b = { 2L }(), a = text, c = { 3 }())
    return "$s1|$s2|$s3|$s4|$s5|$s6|$s7|$s8|$s9|$s10|$s11|$s12|$s13|$s14|$s15|$s16|$s17|$s18|$s19"
}

fun box(): String {
    val out = runAll(7, 8u, "ok")
    val b5 = Box(5).toString()
    val exp = "kotlin.Unit_1_2|kotlin.Unit_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|${b5}_1_2|${b5}_1_2|5_1_2|5_1_2|${b5}_2_3|5_2_3|hello_2_3|7_2_3|8_2_3|ok_2_3"
    return if (out == exp) "OK" else "fail: $out"
}
