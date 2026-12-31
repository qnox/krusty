fun kind(list: List<Int>): String = if (list is MutableList<Int>) "mutable" else "read-only"

fun box(): String {
    val fixed = listOf(1, 2, 3)
    val grown = mutableListOf(1, 2, 3)
    val snapshot = grown.toList()
    grown.add(4)
    val iterable: Iterable<Int> = grown
    return listOf(
        "listOf ${kind(fixed.toList())} same=${fixed.toList() === fixed}",
        "mutableListOf ${kind(snapshot)} $snapshot",
        "sublist ${kind(grown.subList(1, 3).toList())} ${grown.subList(1, 3).toList()}",
        "set ${kind(setOf(3, 1, 2).toList())} ${setOf(3, 1, 2).toList()}",
        "range ${kind((1..3).toList())} ${(1..3).toList()}",
        "iterable ${kind(iterable.toList())} ${iterable.toList()}",
        "empty ${kind(mutableListOf<Int>().toList())}",
    ).joinToString("; ")
}
