// WITH_STDLIB

private fun sampleHashMap(entries: Int): HashMap<String, Int> {
    val map = HashMap<String, Int>()
    for (i in 0 until entries) {
        map["k$i"] = i
    }
    return map
}

class DelegatedCollection : Collection<String> by ArrayList<String>(listOf("a", "b"))
class DelegatedMutableCollection : MutableCollection<String> by ArrayList<String>(listOf("x"))
class DelegatedList : List<String> by ArrayList<String>(listOf("a", "b", "c"))
class DelegatedMap : Map<String, Int> by sampleHashMap(2)
class DelegatedMutableMap : MutableMap<String, Int> by sampleHashMap(1)

fun box(): String {
    if (DelegatedCollection().size != 2) return "fail collection"
    if (DelegatedMutableCollection().size != 1) return "fail mutable collection"
    if (DelegatedList().size != 3) return "fail list"
    if (DelegatedMap().size != 2) return "fail map"
    if (DelegatedMutableMap().size != 1) return "fail mutable map"
    return "OK"
}
