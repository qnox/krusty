// WITH_STDLIB
// `ArrayList` has its `contains` and `containsAll` from `AbstractCollection`, as a set has. A program
// that also has a class over one of the library's abstract collections, its own or `ArrayDeque`,
// reads the library's own collections as before.
class Backwards(private val items: MutableList<Int>) : AbstractMutableList<Int>() {
    override val size: Int get() = items.size
    override fun get(index: Int): Int = items[items.size - 1 - index]
    override fun set(index: Int, element: Int): Int = items.set(items.size - 1 - index, element)
    override fun add(index: Int, element: Int) = items.add(items.size - index, element)
    override fun removeAt(index: Int): Int = items.removeAt(items.size - 1 - index)
}

class Tags(private val items: MutableSet<String>) : AbstractMutableSet<String>() {
    override val size: Int get() = items.size
    override fun iterator(): MutableIterator<String> = items.iterator()
    override fun add(element: String): Boolean = items.add(element)
}

fun numbers(list: MutableList<Int>): String =
    "${list.size} ${list.contains(2)} ${2 in list} ${9 in list} ${list.containsAll(listOf(1, 2))} " +
        "${list.containsAll(listOf(1, 9))} ${list.indexOf(2)} ${list.lastIndexOf(9)} $list"

fun words(set: MutableSet<String>): String =
    "${set.size} ${set.contains("a")} ${set.containsAll(listOf("a", "b"))} " +
        "${set.containsAll(listOf("z"))} ${set.removeAll(listOf("a"))} ${set.retainAll(listOf("b"))} $set"

fun box(): String {
    val list = arrayListOf(1, 2, 3)
    val direct = "${list.size} ${list.contains(2)} ${2 in list} ${9 in list} ${list.containsAll(listOf(1, 2))} " +
        "${list.containsAll(listOf(1, 9))} ${list.indexOf(2)} ${list.lastIndexOf(9)} $list"
    if (direct != "3 true true false true false 1 -1 [1, 2, 3]") return "ArrayList: $direct"
    if (numbers(list) != direct) return "MutableList: ${numbers(list)}"
    val deque = numbers(ArrayDeque(listOf(1, 2, 3)))
    if (deque != direct) return "ArrayDeque: $deque"
    val own = numbers(Backwards(mutableListOf(3, 2, 1)))
    if (own != direct) return "own list: $own"

    val strings = arrayListOf("a", "b")
    if (!strings.contains("b") || !strings.containsAll(listOf("a", "b"))) return "strings"

    val expected = "2 true true false true false [b]"
    val hashed = hashSetOf("a", "b")
    val set = "${hashed.size} ${hashed.contains("a")} ${hashed.containsAll(listOf("a", "b"))} " +
        "${hashed.containsAll(listOf("z"))} ${hashed.removeAll(listOf("a"))} ${hashed.retainAll(listOf("b"))} $hashed"
    if (set != expected) return "HashSet: $set"
    val linked = linkedSetOf("a", "b")
    if (!linked.containsAll(listOf("a", "b")) || words(linked) != expected) return "LinkedHashSet"
    val tags = words(Tags(mutableSetOf("a", "b")))
    if (tags != expected) return "own set: $tags"
    return "OK"
}
