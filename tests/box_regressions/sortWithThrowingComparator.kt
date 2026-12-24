// A comparator that throws ends the sort that called it: the exception reaches the caller after
// one call, and the list holds what kotlinc leaves. `sortedWith` answers a new list and is stable.
class Boom(val reason: String) : RuntimeException(reason)

fun box(): String {
    val list = mutableListOf(3, 1, 2)
    var calls = 0
    try {
        list.sortWith(Comparator { _, _ -> calls++; throw Boom("sortWith") })
        return "sortWith did not throw"
    } catch (e: Boom) {
        if (e.reason != "sortWith") return "sortWith threw ${e.reason}"
    }
    if (calls != 1) return "sortWith called the comparator $calls times"
    if (list != listOf(3, 1, 2)) return "sortWith moved elements: $list"

    calls = 0
    try {
        listOf(3, 1, 2).sortedWith(Comparator { _, _ -> calls++; throw Boom("sortedWith") })
        return "sortedWith did not throw"
    } catch (e: Boom) {
        if (e.reason != "sortedWith") return "sortedWith threw ${e.reason}"
    }
    if (calls != 1) return "sortedWith called the comparator $calls times"

    val source = listOf("b1", "a1", "b0", "a0", "c0")
    val sorted = source.sortedWith(Comparator { x, y -> x[0] - y[0] })
    if (sorted != listOf("a1", "a0", "b1", "b0", "c0")) return "sortedWith order: $sorted"
    if (source != listOf("b1", "a1", "b0", "a0", "c0")) return "sortedWith changed its receiver: $source"

    val built = buildList { add(3); add(1); add(2) }
    val inOrder = built.sortedWith(Comparator { x, y -> x - y })
    if (inOrder != listOf(1, 2, 3)) return "built sortedWith: $inOrder"
    return "OK"
}
