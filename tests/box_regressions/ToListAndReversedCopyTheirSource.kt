// `toList()` and `reversed()` take a snapshot: later writes to the source are not seen, whatever the
// receiver is, and an empty receiver gives an empty list.
fun box(): String {
    val source = mutableListOf(1, 2, 3, 4, 5)
    val copy = source.toList()
    val backwards = source.reversed()
    source.add(6)
    if (copy != listOf(1, 2, 3, 4, 5)) return "copy " + copy
    if (backwards != listOf(5, 4, 3, 2, 1)) return "reversed " + backwards
    if (setOf(3, 1, 2).toList() != listOf(3, 1, 2)) return "set"
    if (setOf("b", "a").reversed() != listOf("a", "b")) return "set reversed"
    if ((1..4).toList() != listOf(1, 2, 3, 4)) return "range"
    if ((1..0).toList() != emptyList<Int>()) return "empty range"
    if (emptyList<String>().toList().isNotEmpty()) return "empty"
    if ("abc".toList() != listOf('a', 'b', 'c')) return "string"
    if (arrayOf("x", "y").toList() != listOf("x", "y")) return "array"
    if (mapOf(1 to 2, 3 to 4).entries.toList().size != 2) return "entries"
    if (mapOf(1 to 2, 3 to 4).keys.reversed() != listOf(3, 1)) return "keys"
    if (listOf(1, 2, 3).asReversed().toList() != listOf(3, 2, 1)) return "asReversed"
    val big = (1..1000).toList()
    if (big.size != 1000 || big[999] != 1000 || big.reversed()[0] != 1000) return "big"
    return "OK"
}
