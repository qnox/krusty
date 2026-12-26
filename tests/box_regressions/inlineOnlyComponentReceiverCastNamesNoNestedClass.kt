// WITH_STDLIB
// `component1` and `component2` of `Map.Entry` are `@InlineOnly`, and their bodies load the receiver
// first, so the call is evaluated in place. The cast the compiler inserts on `first()`'s generic
// result is still no mapping of `Map.Entry`: kotlinc lists no `InnerClasses` row for it.
fun firstKey(map: Map<Int, String>): Int = map.entries.first().component1()

fun firstValue(map: Map<Int, String>): String = map.entries.first().component2()

fun box(): String {
    val map = mapOf(1 to "a")
    if (firstKey(map) != 1) return "key: ${firstKey(map)}"
    if (firstValue(map) != "a") return "value: ${firstValue(map)}"
    return "OK"
}
