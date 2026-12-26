// An operator declared by a type parameter's second bound answers operator syntax, as it answers a
// call by name.

interface Node {
    val rank: Int
}

interface Slots {
    operator fun get(index: Int): String

    operator fun plus(suffix: String): String

    operator fun unaryMinus(): String

    operator fun contains(value: String): Boolean

    operator fun set(index: Int, value: String)

    operator fun plusAssign(value: String)
}

class Item(override val rank: Int) : Node, Comparable<Item>, Slots {
    override fun compareTo(other: Item): Int = rank - other.rank

    override fun get(index: Int): String = "K"

    override fun plus(suffix: String): String = suffix

    override fun unaryMinus(): String = ""

    override fun contains(value: String): Boolean = value == "a"

    var stored: String = ""

    override fun set(index: Int, value: String) {
        stored += value
    }

    override fun plusAssign(value: String) {
        stored += value
    }
}

fun <T> less(x: T, y: T): Boolean where T : Node, T : Comparable<T> = x < y

fun <T> first(x: T): String where T : Node, T : Slots = x[0]

fun <T> joined(x: T): String where T : Node, T : Slots = x + "O"

fun <T> negated(x: T): String where T : Node, T : Slots = -x

fun <T> holds(x: T): Boolean where T : Node, T : Slots = "a" in x

fun <T> store(x: T) where T : Node, T : Slots {
    x[0] = "s"
    x += "t"
}

class Heap<T>(private val items: Array<T>) where T : Node, T : Comparable<T> {
    fun sorted(): Boolean = items[0]!! < items[1]!!
}

fun box(): String {
    val low = Item(1)
    val high = Item(2)
    if (!less(low, high) || less(high, low)) return "less"
    if (!Heap(arrayOf(low, high)).sorted()) return "heap"
    if (negated(low) != "" || !holds(low)) return "unary"
    store(low)
    if (low.stored != "st") return "store"
    return joined(low) + first(low)
}
