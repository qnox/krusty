fun <T> id(x: T) = x

fun <K, V> table(entry: Pair<K, V>): Map<K, V> = mapOf(entry)
fun <K, V> table(vararg entries: Pair<K, V>): Map<K, V> = mapOf(*entries)

fun box(): String {
    val handlers: Map<String, (String) -> String> = table("k" to id { a -> a + "K" })
    val library: Map<String, (String) -> String> = mapOf("k" to id { a -> a + "K" })
    val first = handlers.getValue("k")("O")
    val second = library.getValue("k")("O")
    return if (first == "OK" && second == "OK") "OK" else "FAIL: $first $second"
}
