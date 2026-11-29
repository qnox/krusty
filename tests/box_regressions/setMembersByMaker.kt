// A set member call reaches the implementation of whoever made the set. The file declares sets
// and iterables of its own, so a `Set`-typed receiver may be the program's object or a `HashSet`
// the runtime made, and each must answer through its own members.
class Letters : Iterable<String> {
    override fun iterator(): Iterator<String> = listOf("b", "c").iterator()
}

class Evens(private val limit: Int) : Set<Int> {
    override val size: Int get() = limit
    override fun isEmpty(): Boolean = limit == 0
    override fun contains(element: Int): Boolean = element % 2 == 0 && element / 2 in 0 until limit
    override fun containsAll(elements: Collection<Int>): Boolean = elements.all { contains(it) }
    override fun iterator(): Iterator<Int> = (0 until limit).map { it * 2 }.iterator()
}

fun box(): String {
    val seen: MutableSet<String> = HashSet()
    if (!seen.add("a")) return "Fail add"
    for (letter in Letters()) seen.add(letter)
    if (seen.add("b")) return "Fail add twice"
    if (!seen.contains("c")) return "Fail contains"
    if (!seen.remove("a")) return "Fail remove"
    if (seen.size != 2) return "Fail size: $seen"

    val evens: Set<Int> = Evens(3)
    if (!evens.contains(4)) return "Fail evens contains"
    if (evens.contains(3)) return "Fail evens contains odd"
    if (evens.size != 3) return "Fail evens size"
    if (!evens.containsAll(listOf(0, 2))) return "Fail evens containsAll"
    return "OK"
}
