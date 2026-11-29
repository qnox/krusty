// `==` and `!=` between primitive Doubles and Floats as values, as conditions, under `!`, in
// short-circuit chains, in loops and as `when` conditions. Before 2.5 kotlinc materializes the
// IEEE comparison's Boolean before branching on it; from 2.5 it branches on the comparison itself.

fun equal(a: Double, b: Double): Boolean = a == b
fun notEqual(a: Double, b: Double): Boolean = a != b
fun notEqualNegated(a: Double, b: Double): Boolean = !(a != b)
fun equalNegated(a: Double, b: Double): Boolean = !(a == b)
fun floatEqual(a: Float, b: Float): Boolean = a == b
fun floatNotEqual(a: Float, b: Float): Boolean = a != b
fun choose(a: Double, b: Double): String = if (a == b) "eq" else "ne"
fun chooseNot(a: Double, b: Double): String = if (a != b) "ne" else "eq"
fun both(a: Double, b: Double, c: Boolean): String = if (a == b && c) "y" else "n"
fun either(a: Double, b: Double, c: Boolean): String = if (a == b || c) "y" else "n"
fun eitherNot(a: Double, b: Double, c: Boolean): String = if (a != b || c) "y" else "n"
fun whenEqual(a: Double, b: Double): String = when {
    a == b -> "eq"
    else -> "ne"
}
fun whenSubject(a: Double): String = when (a) {
    1.0 -> "one"
    else -> "other"
}
fun countWhileEqual(start: Double, end: Double): Int {
    var n = 0
    var x = start
    while (x == end) {
        n++
        x += 1.0
    }
    return n
}
fun countUntilEqual(start: Double, end: Double): Int {
    var n = 0
    var x = start
    while (x != end) {
        n++
        x += 1.0
    }
    return n
}
fun notLess(a: Long, b: Long): Boolean = !(a < b)
fun notLessFloat(a: Float, b: Float): Boolean = !(a < b)
fun notSame(a: Any, b: Any): Boolean = !(a === b)
fun notEqualStrings(a: String, b: String): Boolean = !(a == b)

fun box(): String {
    val nan = Double.NaN
    if (!equal(1.0, 1.0) || equal(nan, nan) || !equal(0.0, -0.0)) return "fail: equal"
    if (notEqual(1.0, 1.0) || !notEqual(nan, nan)) return "fail: notEqual"
    if (!notEqualNegated(2.0, 2.0) || equalNegated(2.0, 2.0)) return "fail: negated"
    if (!floatEqual(1f, 1f) || floatNotEqual(1f, 1f)) return "fail: float"
    if (choose(1.0, 1.0) != "eq" || chooseNot(1.0, 2.0) != "ne") return "fail: choose"
    if (both(1.0, 1.0, false) != "n" || either(1.0, 2.0, true) != "y") return "fail: chains"
    if (eitherNot(1.0, 1.0, false) != "n") return "fail: eitherNot"
    if (whenEqual(nan, nan) != "ne" || whenSubject(1.0) != "one") return "fail: when"
    if (countWhileEqual(1.0, 1.0) != 1 || countUntilEqual(1.0, 4.0) != 3) return "fail: loops"
    if (!notLess(2L, 1L) || notLessFloat(1f, 2f) || !notLessFloat(Float.NaN, 1f)) return "fail: notLess"
    if (notSame("a", "a") || !notEqualStrings("a", "b")) return "fail: references"
    return "OK"
}
