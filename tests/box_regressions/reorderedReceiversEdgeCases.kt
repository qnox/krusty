object Obj {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
}
fun Obj.extObj(a: Int, b: Long): String = "${a}_${b}"
fun Int.ext(a: Int, b: Long): String = "${this}_${a}_${b}"
fun Double.ext(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun Int?.extNull(a: Int, b: Long): String = "${this}_${a}_${b}"
fun <T> T.extGen(a: Int, b: Long): String = "${this}_${a}_${b}"
fun (() -> Int).extLambda(a: Int, b: Long): String = "${this()}_${a}_${b}"
inline fun Double.inlExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun Double.extDef(a: Int, b: Long, c: Int = 3): String = "${this.toInt()}_${a}_${b}_${c}"
open class Base {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
}
class Sub : Base()

fun mkInt(): Int = 1
fun mkDouble(): Double = 1.0
fun <T> id(x: T): T = x

fun exercise(any: Any, base: Base?, nullableInt: Int?): String {
    val v = 1
    var m = 1
    val s1 = Obj.mem(b = { 2L }(), a = { 1 }())
    val s2 = Obj.extObj(b = { 2L }(), a = { 1 }())
    val s3 = 1.extNull(b = { 2L }(), a = { 1 }())
    val s4 = v.extNull(b = { 2L }(), a = { 1 }())
    val s5 = m.extNull(b = { 2L }(), a = { 1 }())
    val s6 = mkInt().extNull(b = { 2L }(), a = { 1 }())
    val s7 = 1.extGen(b = { 2L }(), a = { 1 }())
    val s8 = 1.0.inlExt(b = { 2L }(), a = { 1 }())
    val s9 = mkDouble().inlExt(b = { 2L }(), a = { 1 }())
    val s10 = run { val tmp = 1.0; tmp }.extGen(b = { val bTmp = 2L; bTmp }(), a = { val aTmp = 1; aTmp }())
    val s11 = run { val t = Sub(); t }.mem(b = { val bTmp = 2L; bTmp }(), a = { val aTmp = 1; aTmp }())
    val s12 = ({ 1 }).extLambda(b = { 2L }(), a = { 1 }())
    val s13 = if (any is Sub) any.mem(b = { 2L }(), a = { 1 }()) else "no"
    val s14 = if (any is Double) any.ext(b = { 2L }(), a = { 1 }()) else "no"
    val s15 = 1.0.extDef(b = { 2L }(), a = { 1 }())
    val s16 = base?.mem(b = { 2L }(), a = { 1 }())
    val s17 = nullableInt?.ext(b = { 2L }(), a = { 1 }())
    val s18 = nullableInt?.extNull(b = { 2L }(), a = { 1 }())
    val s19 = id("hi").extGen(b = { 2L }(), a = { 1 }())
    val s20 = id(Sub()).mem(b = { 2L }(), a = { 1 }())
    return "$s1|$s2|$s3|$s4|$s5|$s6|$s7|$s8|$s9|$s10|$s11|$s12|$s13|$s14|$s15|$s16|$s17|$s18|$s19|$s20"
}

fun box(): String {
    val out = exercise(Sub(), Base(), 9)
    val exp = "1_2|1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1.0_1_2|1_2|1_1_2|1_2|no|1_1_2_3|1_2|9_1_2|9_1_2|hi_1_2|1_2"
    return if (out == exp) "OK" else "fail: $out"
}
