// `toList()` answers the receiver's elements in its iteration order, whatever the receiver is:
// a range, a class of the program, a collection the library made, or an empty one of each. An
// exception from the receiver's own `next()` reaches the caller.
class Countdown(private val from: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var left = from
        override fun hasNext(): Boolean = left > 0
        override fun next(): Int = left--
    }
}

class Bag(private val items: List<String>) : AbstractCollection<String>() {
    override val size: Int get() = items.size
    override fun iterator(): Iterator<String> = items.iterator()
}

class Failing(private val good: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var given = 0
        override fun hasNext(): Boolean = true
        override fun next(): Int {
            if (given == good) throw IllegalStateException("no element $given")
            return given++
        }
    }
}

val failures = mutableListOf<String>()

fun <T> check(name: String, actual: List<T>, expected: List<T>) {
    if (actual != expected || actual.size != expected.size) failures.add("$name: $actual")
}

fun box(): String {
    check("range of five", (1..5).toList(), listOf(1, 2, 3, 4, 5))
    check("range of seven down", (7 downTo 1).toList(), listOf(7, 6, 5, 4, 3, 2, 1))
    check("stepped range", (0..10 step 5).toList(), listOf(0, 5, 10))
    check("empty range", (1..0).toList(), emptyList())
    check("char range", ('a'..'c').toList(), listOf('a', 'b', 'c'))
    check("long range", (1L..3L).toList(), listOf(1L, 2L, 3L))

    check("own iterable of five", Countdown(5).toList(), listOf(5, 4, 3, 2, 1))
    check("own iterable of four", Countdown(4).toList(), listOf(4, 3, 2, 1))
    check("own iterable of one", Countdown(1).toList(), listOf(1))
    check("empty own iterable", Countdown(0).toList(), emptyList())
    for (count in listOf(9, 10, 11, 20, 21, 1000)) {
        check("own iterable of $count", Countdown(count).toList(), List(count) { count - it })
    }
    check("own collection", Bag(listOf("a", "b", "c")).toList(), listOf("a", "b", "c"))
    check("own collection of one", Bag(listOf("a")).toList(), listOf("a"))
    check("empty own collection", Bag(emptyList()).toList(), emptyList())

    check("growable list", mutableListOf(3, 1, 2).toList(), listOf(3, 1, 2))
    check("empty growable list", mutableListOf<Int>().toList(), emptyList())
    check("read-only list", listOf(3, 1, 2).toList(), listOf(3, 1, 2))
    check("one-element list", listOf(3).toList(), listOf(3))
    check("empty list", emptyList<Int>().toList(), emptyList())
    check("sublist", mutableListOf(1, 2, 3, 4, 5).subList(1, 4).toList(), listOf(2, 3, 4))
    check("empty sublist", mutableListOf(1, 2, 3).subList(1, 1).toList(), emptyList())
    check("set", linkedSetOf(3, 1, 2).toList(), listOf(3, 1, 2))
    check("empty set", emptySet<Int>().toList(), emptyList())
    check("empty mutable set", mutableSetOf<Int>().toList(), emptyList())

    val map = linkedMapOf("b" to 2, "a" to 1, "c" to 3)
    check("map keys", map.keys.toList(), listOf("b", "a", "c"))
    check("map values", map.values.toList(), listOf(2, 1, 3))
    check("map entries", map.entries.toList().map { "${it.key}=${it.value}" }, listOf("b=2", "a=1", "c=3"))
    check("empty map keys", mutableMapOf<String, Int>().keys.toList(), emptyList())
    check("empty map entries", mutableMapOf<String, Int>().entries.toList(), emptyList())

    check("nullable elements", listOf(1, null, 3).toMutableList().toList(), listOf(1, null, 3))
    check("sequence as iterable", sequenceOf(1, 2, 3).asIterable().toList(), listOf(1, 2, 3))

    for (good in listOf(0, 1, 3)) {
        try {
            failures.add("failing after $good: ${Failing(good).toList()}")
        } catch (e: IllegalStateException) {
            if (e.message != "no element $good") failures.add("failing after $good: ${e.message}")
        }
    }

    return if (failures.isEmpty()) "OK" else failures.joinToString("; ")
}
