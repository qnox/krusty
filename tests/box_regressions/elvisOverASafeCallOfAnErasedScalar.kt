fun entryValue(e: Map.Entry<String, Int>?): Int = e?.value ?: 0

fun pairSecond(p: Pair<String, Int>?): Int = p?.second ?: -1

fun firstMatch(m: Map<String, Int>, key: String): Int =
    m.entries.firstOrNull { it.key == key }?.value ?: -1

fun box(): String {
    val m = mapOf("a" to 1, "b" to 2)
    val got = listOf(
        entryValue(m.entries.first()),
        entryValue(null),
        pairSecond("x" to 5),
        pairSecond(null),
        firstMatch(m, "b"),
        firstMatch(m, "z"),
    )
    return if (got == listOf(1, 0, 5, -1, 2, -1)) "OK" else "fail $got"
}
