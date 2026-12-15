// WITH_STDLIB
fun lessBS(a: Byte, b: Short) = a < b
fun lessSB(a: Short, b: Byte) = a < b
fun lessEqBB(a: Byte, b: Byte) = a <= b
fun greaterSS(a: Short, b: Short) = a > b
fun greaterEqBS(a: Byte, b: Short) = a >= b
fun lessBI(a: Byte, b: Int) = a < b
fun lessSL(a: Short, b: Long) = a < b
fun lessCC(a: Char, b: Char) = a < b
fun greaterEqCC(a: Char, b: Char) = a >= b
fun lessFF(a: Float, b: Float) = a < b
fun lessDD(a: Double, b: Double) = a < b
fun lessFD(a: Float, b: Double) = a < b
fun nanLess(a: Double, b: Double) = a < b
fun nanGreaterEq(a: Double, b: Double) = a >= b

fun plusB(a: Byte) = +a
fun minusB(a: Byte) = -a
fun plusS(a: Short) = +a
fun minusS(a: Short) = -a

fun box(): String {
    val bMin: Byte = Byte.MIN_VALUE
    val bMax: Byte = Byte.MAX_VALUE
    val sMin: Short = Short.MIN_VALUE
    val sMax: Short = Short.MAX_VALUE
    if (!lessBS(bMax, sMax)) return "FAIL lessBS"
    if (lessBS(bMax, 127.toShort())) return "FAIL lessBS equal"
    if (!lessSB(sMin, bMin)) return "FAIL lessSB"
    if (!lessEqBB(bMin, bMax) || !lessEqBB(bMax, bMax) || lessEqBB(bMax, bMin)) return "FAIL lessEqBB"
    if (!greaterSS(sMax, sMin) || greaterSS(sMin, sMax)) return "FAIL greaterSS"
    if (!greaterEqBS(bMax, 127.toShort()) || greaterEqBS(bMin, sMax)) return "FAIL greaterEqBS"
    if (!lessBI(bMax, 128) || lessBI(bMax, 127)) return "FAIL lessBI"
    if (!lessSL(sMax, 40000L) || lessSL(sMax, -1L)) return "FAIL lessSL"
    if (!lessCC('a', 'b') || lessCC('b', 'a') || lessCC('a', 'a')) return "FAIL lessCC"
    if (!greaterEqCC('b', 'a') || !greaterEqCC('a', 'a') || greaterEqCC('a', 'b')) return "FAIL greaterEqCC"
    if (!lessFF(1.0f, 2.0f) || lessFF(2.0f, 1.0f)) return "FAIL lessFF"
    if (!lessDD(-1.0, 0.0) || lessDD(0.0, -1.0)) return "FAIL lessDD"
    if (!lessFD(1.5f, 2.0)) return "FAIL lessFD"
    val nan = Double.NaN
    if (nanLess(nan, 1.0) || nanLess(1.0, nan) || nanGreaterEq(nan, nan)) return "FAIL NaN"

    if (plusB(bMin) != bMin.toInt() || plusB(bMax) != 127) return "FAIL plusB"
    if (minusB(bMin) != 128 || minusB(bMax) != -127) return "FAIL minusB"
    if (plusS(sMin) != sMin.toInt() || plusS(sMax) != 32767) return "FAIL plusS"
    if (minusS(sMin) != 32768 || minusS(sMax) != -32767) return "FAIL minusS"
    return "OK"
}
