// WITH_STDLIB

class Delegating<T>(val list: MutableList<T>) : MutableList<T> by list

fun box(): String {
    val delegating = Delegating(mutableListOf("a1")).also { it.addAll(0, listOf("a2", "a3")) }
    if (delegating.list != listOf("a2", "a3", "a1")) return "Fail 1"
    val collection: MutableCollection<String> = delegating
    if (collection.size != 3 || !collection.contains("a3") || collection.iterator().next() != "a2") return "Fail 2"
    if (delegating.removeAt(0) != "a2" || delegating.size != 2) return "Fail 3"
    return "OK"
}
