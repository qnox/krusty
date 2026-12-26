// WITH_STDLIB
// A call through `Iterator` or `MutableIterator` reaches the iterator behind it whoever made it:
// the library's own list and range iterators, a class of the program, and a class of the program
// that wraps another iterator. A program with many implementors does not change the answers.
class Countdown(private var from: Int) : Iterator<Int> {
    override fun hasNext(): Boolean = from > 0
    override fun next(): Int = from--
}

class Doubling(private val inner: Iterator<Int>) : Iterator<Int> {
    override fun hasNext(): Boolean = inner.hasNext()
    override fun next(): Int = inner.next() * 2
}

class Skipping(private val inner: Iterator<Int>) : Iterator<Int> {
    override fun hasNext(): Boolean = inner.hasNext()
    override fun next(): Int {
        val skipped = inner.next()
        return if (inner.hasNext()) inner.next() + skipped - skipped else -1
    }
}

fun total(iterator: Iterator<Int>): Int {
    var sum = 0
    while (iterator.hasNext()) sum += iterator.next()
    return sum
}

fun box(): String {
    val list = listOf(1, 2, 3, 4)
    if (total(list.iterator()) != 10) return "list iterator"
    if (total((1..4).iterator()) != 10) return "range iterator"
    if (total(Countdown(4)) != 10) return "program iterator"
    if (total(Doubling(list.iterator())) != 20) return "wrapped list iterator"
    if (total(Doubling(Countdown(3))) != 12) return "wrapped program iterator"
    if (total(Skipping(list.iterator())) != 6) return "skipping"
    if (total(mapOf(1 to 2, 3 to 4).values.iterator()) != 6) return "map values iterator"
    if (total(listOf(5, 6).asReversed().iterator()) != 11) return "reversed iterator"
    val mutable = mutableListOf(1, 2, 3, 4)
    val walker: MutableIterator<Int> = mutable.iterator()
    while (walker.hasNext()) if (walker.next() % 2 == 0) walker.remove()
    if (mutable != listOf(1, 3)) return "remove: $mutable"
    var folded = 0
    for (value in Doubling(Countdown(2)).asSequence()) folded += value
    if (folded != 6) return "sequence"
    return "OK"
}
