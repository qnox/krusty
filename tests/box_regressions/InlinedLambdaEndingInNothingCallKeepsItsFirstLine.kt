// A lambda whose body ends in an inlined call of type Nothing (`error(...)`) puts a line in effect
// on dead code; kotlinc's dead-code pass removes it, so the inlined lambda gains no row at its
// frame marker.

fun wrap(value: Any): Any = value

fun orError(values: List<Any?>): List<Any> = values.map { it ?: error("null in list") }

fun wrappedOrError(values: List<Any?>): List<Any> = values.map { wrap(it ?: error("null in list")) }

fun nested(values: List<Any?>): Map<String, Any> =
    values.associate { e ->
        val key = e?.toString() ?: error("null key")
        val value = wrap(e ?: error("null value for key '$key'"))
        key to value
    }

fun box(): String {
    if (orError(listOf("a", 1)) != listOf<Any>("a", 1)) return "FAIL orError"
    if (wrappedOrError(listOf("b", 2)) != listOf<Any>("b", 2)) return "FAIL wrappedOrError"
    if (nested(listOf("c")) != mapOf<String, Any>("c" to "c")) return "FAIL nested"
    try {
        orError(listOf(null))
        return "FAIL no error"
    } catch (e: IllegalStateException) {
        if (e.message != "null in list") return "FAIL message ${e.message}"
    }
    return "OK"
}
