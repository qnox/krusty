// A `Nothing` operand reaches a primitive parameter: the class holding the call must load and verify
// on every backend, and the call never runs.
fun asInt(x: Int): Int = x
fun asLong(x: Long): Long = x
fun asDouble(x: Double): Double = x
fun asBoolean(x: Boolean): Boolean = x

fun pass(n: Nothing): Int = asInt(n) + asLong(n).toInt() + asDouble(n).toInt() + (if (asBoolean(n)) 1 else 0)

fun box(): String {
    try {
        pass(throw IllegalStateException("thrown"))
    } catch (e: IllegalStateException) {
        return if (e.message == "thrown") "OK" else "FAIL: ${e.message}"
    }
    return "FAIL: no exception"
}
