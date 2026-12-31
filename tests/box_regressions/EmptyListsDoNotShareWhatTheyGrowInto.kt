// Lists with nothing in them hold no storage of their own on Native, so growing, clearing and
// collecting must leave every other empty list alone.
fun box(): String {
    val first = ArrayList<String>()
    val second = mutableListOf<String>()
    val third = ArrayList<String>(0)
    val empty: List<String> = emptyList()
    first.add("a")
    if (second.isNotEmpty() || third.isNotEmpty() || empty.isNotEmpty()) return "grown list leaked into another"
    second.addAll(listOf("x", "y", "z", "w", "v"))
    third.add("t")
    if (first != listOf("a") || second.size != 5 || third != listOf("t")) return "elements $first $second $third"
    first.clear()
    if (first.isNotEmpty() || first != empty || first.hashCode() != empty.hashCode()) return "cleared list"
    first.add("again")
    if (first != listOf("again") || !empty.isEmpty()) return "regrown list"

    val many = ArrayList<MutableList<Int>>()
    for (i in 0 until 20000) many.add(ArrayList())
    for (i in many.indices step 3) many[i].add(i)
    var kept = 0
    for (i in many.indices) {
        val list = many[i]
        if (i % 3 == 0) {
            if (list.size != 1 || list[0] != i) return "list $i is $list"
            kept++
        } else if (list.isNotEmpty()) return "list $i is $list"
    }
    if (kept != 6667) return "kept $kept"
    // Nothing else on the heap holds the shared storage alive: collect while only it does.
    var garbage = 0L
    for (i in 0 until 200000) garbage += IntArray(8).size + ArrayList<Int>().size
    if (garbage != 1600000L) return "garbage $garbage"
    if (many[1].isNotEmpty() || ArrayList<Int>().sorted().isNotEmpty()) return "after collection"
    val view = ArrayList<Int>().subList(0, 0)
    if (view.isNotEmpty() || view.toMutableList().apply { add(1) }.size != 1) return "view of an empty list"
    return "OK"
}
