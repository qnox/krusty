// A smart cast to an incomparable type leaves a value of the intersection of its declared and
// proven types. Members called through that intersection override the constituents' members with
// the most specific result, or the intersection of the results when none is most specific, so
// `List<String> & MutableList<*>` reads `String` elements by index, by iterator and in a loop.
fun indexed(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    val first: String = list[0]
    return first
}

fun iterated(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    val first: String = list.iterator().next()
    return first
}

fun looped(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    var joined = ""
    for (element in list) {
        val text: String = element
        joined += text
    }
    return joined
}

interface Named {
    operator fun get(key: String): String
}

interface Lookup {
    operator fun get(key: String): Any
}

// An extension the index selects keeps its own result: only members of the selected member's
// parameter shape take the intersection override's.
operator fun Lookup.get(index: Int): Int = index + 1

class NamedLookup : Named, Lookup {
    override fun get(key: String): String = key
}

fun indexedThroughExtension(named: Named): Int {
    if (named !is Lookup) return -1
    val position: Int = named[0]
    val key: String = named["key"]
    return position + key.length
}

fun box(): String {
    val list = mutableListOf("O", "K")
    if (indexed(list) != "O") return "FAIL indexed: ${indexed(list)}"
    if (iterated(list) != "O") return "FAIL iterated: ${iterated(list)}"
    if (indexedThroughExtension(NamedLookup()) != 4) return "FAIL extension"
    return looped(list)
}
