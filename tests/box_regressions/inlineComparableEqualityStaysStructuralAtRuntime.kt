// FILE: lib.kt
inline fun less(a: Comparable<Double>, b: Double): Boolean = a < b
inline fun equals(a: Comparable<Double>, b: Comparable<Double>): Boolean = a == b
inline fun <T : Comparable<Double>> lessGeneric(a: T, b: Double): Boolean = a < b
inline fun <T : Comparable<Double>> equalsGeneric(a: T, b: Double): Boolean = a == b
inline fun <reified T : Comparable<Double>> lessReified(a: T, b: Double): Boolean = a < b
inline fun <reified T : Comparable<Double>> equalsReified(a: T, b: T): Boolean = a == b
inline fun less754(a: Double, b: Double): Boolean = a < b
inline fun equals754(a: Double, b: Double): Boolean = a == b
inline fun <T : Comparable<Double>> whenGeneric(a: T, b: T): Boolean = when (a) { b -> true; else -> false }
inline fun when754(a: Double, b: Double): Boolean = when (a) { b -> true; else -> false }
// FILE: main.kt
fun box(): String {
if (!less(-0.0, 0.0)) return "fail 1"
if (equals(-0.0, 0.0)) return "fail 2"
if (!lessGeneric(-0.0, 0.0)) return "fail 3"
if (equalsGeneric(-0.0, 0.0)) return "fail 4"
if (!lessReified(-0.0, 0.0)) return "fail 5"
if (equalsReified(-0.0, 0.0)) return "fail 6"
if (less754(-0.0, 0.0)) return "fail 7"
if (!equals754(-0.0, 0.0)) return "fail 8"
if (whenGeneric(-0.0, 0.0)) return "generic when signed zero"
if (!whenGeneric(Double.NaN, Double.NaN)) return "generic when NaN"
if (!when754(-0.0, 0.0)) return "IEEE when signed zero"
if (when754(Double.NaN, Double.NaN)) return "IEEE when NaN"
return "OK"
}
