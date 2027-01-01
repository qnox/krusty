class Entries(private val backing: MutableSet<MutableMap.MutableEntry<String, Int>>) :
    AbstractMutableSet<MutableMap.MutableEntry<String, Int>>() {
    override val size: Int get() = backing.size
    override fun iterator() = backing.iterator()
    override fun add(element: MutableMap.MutableEntry<String, Int>): Boolean = backing.add(element)
    override fun contains(element: MutableMap.MutableEntry<String, Int>): Boolean = backing.contains(element)
    override fun remove(element: MutableMap.MutableEntry<String, Int>): Boolean = backing.remove(element)
}
class Lists(private val backing: List<MutableList<String>>) : AbstractList<MutableList<String>>() {
    override val size: Int get() = backing.size
    override fun get(index: Int): MutableList<String> = backing[index]
    override fun contains(element: MutableList<String>): Boolean = backing.contains(element)
    override fun indexOf(element: MutableList<String>): Int = backing.indexOf(element)
}
class Funs(private val backing: Set<() -> Int>) : Set<() -> Int> by backing
class Views(private val backing: Collection<MutableSet<Int>>) : Collection<MutableSet<Int>> {
    override val size: Int get() = backing.size
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator() = backing.iterator()
    override fun contains(element: MutableSet<Int>): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<MutableSet<Int>>): Boolean = backing.containsAll(elements)
}

fun box(): String {
    val entries: MutableSet<Any?> = Entries(linkedMapOf("a" to 1).entries) as MutableSet<Any?>
    if (entries.contains("a")) return "entries"
    val lists: List<Any?> = Lists(listOf(mutableListOf("a")))
    if (lists.contains("a") || lists.indexOf(1) != -1 || !lists.contains(mutableListOf("a"))) return "lists"
    return "OK"
}
