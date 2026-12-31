// WITH_STDLIB

fun <T : Int> intLeft(x: T?, y: T): Boolean = x == y

fun <T : Int> intRight(x: T, y: T?): Boolean = x == y

fun <T : Int> intBoth(x: T?, y: T?): Boolean = x != y

fun <T : Char> charLeft(x: T?, y: T): Boolean = x == y

fun <T : Long> longLeft(x: T?, y: T): Boolean = x == y

fun <T : Double> doubleLeft(x: T?, y: T): Boolean = x == y

fun <T : Float> floatRight(x: T, y: T?): Boolean = x == y

fun <T : Double> doubleBoth(x: T?, y: T?): Boolean = x == y

fun box(): String {
    if (!intLeft(1000, 1000) || intLeft(null, 1000) || intLeft(1, 2)) return "fail 1"
    if (!intRight(1000, 1000) || intRight(1000, null)) return "fail 2"
    if (intBoth(null as Int?, null) || !intBoth(1, null)) return "fail 3"
    if (!charLeft('a', 'a') || charLeft(null, 'a')) return "fail 4"
    if (!longLeft(1000L, 1000L) || longLeft(null, 1L)) return "fail 5"
    if (!doubleLeft(1.5, 1.5) || doubleLeft(null, 1.5)) return "fail 6"
    if (doubleLeft(Double.NaN, Double.NaN) || !doubleLeft(0.0, -0.0)) return "fail 7"
    if (floatRight(Float.NaN, Float.NaN) || !floatRight(0.0f, -0.0f)) return "fail 8"
    if (doubleBoth(Double.NaN, Double.NaN) || !doubleBoth(0.0, -0.0)) return "fail 9"
    return "OK"
}
