
fun strings(value: Any?): List<String> =
    (value as? List<*>)?.filterIsInstance<String>() ?: emptyList()

fun box(): String {
    val values: Any? = listOf("a", 1, "b")
    return if (strings(values) == listOf("a", "b") && strings(null).isEmpty()) "OK" else "FAIL"
}
