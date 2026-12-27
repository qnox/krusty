// An operator declared by a type parameter's second bound answers operator syntax, as it answers a
// call by name.

interface Node {
    val rank: Int
}

class Span(private val from: Int, private val to: Int) {
    operator fun contains(value: Int): Boolean = value >= from && value <= to

    operator fun iterator(): Iterator<Int> = listOf(from, to).iterator()
}

interface Slots {
    operator fun get(index: Int): String

    operator fun plus(suffix: String): String

    operator fun unaryMinus(): String

    operator fun contains(value: String): Boolean

    operator fun set(index: Int, value: String)

    operator fun plusAssign(value: String)

    operator fun rangeTo(end: Int): Span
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

    override fun rangeTo(end: Int): Span = Span(rank, end)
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

// The bound belongs to the receiver expression, which is not always the one the operator is
// written on.
fun <T> between(x: T): Boolean where T : Node, T : Slots = 2 in x..3

fun <T> nested(xs: Array<T>) where T : Node, T : Slots {
    xs[0][1] = "u"
    xs[0] += "v"
}

fun <T> counted(xs: Array<T>): Int where T : Node, T : Slots {
    var total = 0
    for (value in xs[0]..3) total += value
    return total
}

// An extension of one bound still applies where another bound only declares the operator's name.
fun <T> keyed(x: T): String where T : Node, T : Slots {
    operator fun Node.get(key: String): String = key
    return x["N"]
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
    if (!between(low)) return "range"
    low.stored = ""
    nested(arrayOf(low))
    if (low.stored != "uv") return "nested"
    if (counted(arrayOf(low)) != 4) return "counted"
    if (keyed(low) != "N") return "keyed"
    return joined(low) + first(low)
}
