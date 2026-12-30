// A source class that specializes a collection publishes the final checked entry of each member it
// takes from the collection, so a subclass overriding one does not declare it again.
abstract class Numbers : AbstractList<Long>()

abstract class Ages : AbstractMap<String, Int>()

class Sevens : Numbers() {
    override val size: Int get() = 1
    override fun get(index: Int): Long = 7L
    override fun contains(element: Long): Boolean = element == 7L
    override fun indexOf(element: Long): Int = if (element == 7L) 0 else -1
}

class OneAge : Ages() {
    override val entries: Set<Map.Entry<String, Int>> get() = emptySet()
    override fun containsKey(key: String): Boolean = key == "a"
    override fun get(key: String): Int? = if (key == "a") 1 else null
}

fun box(): String {
    val list: List<Long> = Sevens()
    if (!list.contains(7L) || list.indexOf(7L) != 0 || list.size != 1) return "list"
    val map: Map<String, Int> = OneAge()
    if (!map.containsKey("a") || map["a"] != 1) return "map"
    return "OK"
}
