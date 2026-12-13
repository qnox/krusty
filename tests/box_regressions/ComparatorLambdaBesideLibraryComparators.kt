// A library sort calls `Comparator.compare` on whatever comparator it is handed. A lambda converted
// to `Comparator` answers that call with its own body even where the program also sorts with the
// library's own comparators, which implement the same member.
fun box(): String {
    val natural = arrayOf("b", "c", "a")
    natural.sortWith(naturalOrder())
    if (natural.toList() != listOf("a", "b", "c")) return "natural ${natural.toList()}"
    val reversed = arrayOf("a", "c", "b")
    reversed.sortWith(reverseOrder())
    if (reversed.toList() != listOf("c", "b", "a")) return "reversed ${reversed.toList()}"
    val byLength = arrayOf("zz", "a", "yyy")
    byLength.sortWith(Comparator<String> { x, y -> x.length - y.length })
    if (byLength.toList() != listOf("a", "zz", "yyy")) return "byLength ${byLength.toList()}"
    val bySelector = mutableListOf("zz", "a", "yyy")
    bySelector.sortWith(compareBy { it.length })
    if (bySelector != listOf("a", "zz", "yyy")) return "bySelector $bySelector"
    return "OK"
}
