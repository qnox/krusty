val byCount: (Pair<String, Int>) -> Comparable<*>? = { it.second }

fun orderedBy(vararg selectors: (Pair<String, Int>) -> Comparable<*>?): Comparator<Pair<String, Int>> =
    compareBy(*selectors)

fun anyOf(pair: Pair<String, Int>, select: (Pair<String, Int>) -> Any): Any = select(pair)

fun box(): String {
    val items = listOf("b" to 2, "a" to 2, "c" to 1)
    val sorted = items.sortedWith(orderedBy({ it.second }, { it.first }))
    if (sorted != listOf("c" to 1, "a" to 2, "b" to 2)) return "Fail sorted $sorted"
    val byValue = items.sortedBy { it.second }.map { it.first }
    if (byValue != listOf("c", "b", "a") && byValue != listOf("c", "a", "b")) return "Fail by value $byValue"
    if (byCount("x" to 7) != 7) return "Fail count"
    if (anyOf("y" to 9) { it.second } != 9) return "Fail any"
    return "OK"
}
