// WITH_STDLIB
// A source `as` never converts a number: a value of one primitive type cast to another is boxed
// and checked against the target's box, so it throws `ClassCastException`.

inline fun <reified T : Number> T.asDouble(): Double = this as Double

fun box(): String {
    val long = 3L
    try {
        long.asDouble()
        return "Fail: a Long cast to Double"
    } catch (expected: ClassCastException) {
    }
    if (2.5.asDouble() != 2.5) return "Fail: a Double cast to Double"
    return "OK"
}
