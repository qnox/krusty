// `MutableList.addAll(index, elements)` inserts the argument's elements at the index, in iteration
// order, and answers whether the argument held any. The argument may be another list or any
// collection of the program, the receiver may be a range of a list, and an index outside the list
// raises before anything moves.
class Evens(private val limit: Int) : Collection<Int> {
    override val size: Int get() = limit
    override fun isEmpty() = limit == 0
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        var next = 0
        override fun hasNext() = next < limit
        override fun next() = 2 * next++
    }
    override fun contains(element: Int) = element % 2 == 0 && element < 2 * limit
    override fun containsAll(elements: Collection<Int>): Boolean {
        for (element in elements) if (!contains(element)) return false
        return true
    }
}

class Broken : Collection<Int> {
    override val size: Int get() = 2
    override fun isEmpty() = false
    override fun iterator(): Iterator<Int> = throw IllegalStateException("no iterator")
    override fun contains(element: Int) = false
    override fun containsAll(elements: Collection<Int>) = false
}

fun text(list: List<Int>): String {
    var text = ""
    for (element in list) text += "$element,"
    return text
}

fun box(): String {
    val list: MutableList<Int> = mutableListOf(10, 20)
    if (!list.addAll(0, listOf(1, 2))) return "front answer"
    if (text(list) != "1,2,10,20,") return "front: ${text(list)}"
    if (!list.addAll(2, listOf(7))) return "middle answer"
    if (text(list) != "1,2,7,10,20,") return "middle: ${text(list)}"
    if (!list.addAll(list.size, listOf(30, 40))) return "end answer"
    if (text(list) != "1,2,7,10,20,30,40,") return "end: ${text(list)}"
    if (list.addAll(3, emptyList())) return "empty answer"
    if (text(list) != "1,2,7,10,20,30,40,") return "empty: ${text(list)}"

    val other: MutableList<Int> = mutableListOf(5)
    if (!other.addAll(1, Evens(3))) return "collection answer"
    if (text(other) != "5,0,2,4,") return "collection: ${text(other)}"

    val view = other.subList(1, 3)
    if (!view.addAll(1, listOf(8, 9))) return "range answer"
    if (text(view) != "0,8,9,2,") return "range: ${text(view)}"
    if (text(other) != "5,0,8,9,2,4,") return "parent: ${text(other)}"

    try {
        other.addAll(7, listOf(1))
        return "past the end"
    } catch (e: IndexOutOfBoundsException) {
    }
    try {
        other.addAll(-1, listOf(1))
        return "before the start"
    } catch (e: IndexOutOfBoundsException) {
    }
    if (text(other) != "5,0,8,9,2,4,") return "untouched: ${text(other)}"

    try {
        other.addAll(1, Broken())
        return "broken iterator"
    } catch (e: IllegalStateException) {
        if (e.message != "no iterator") return "iterator failure: ${e.message}"
    }

    val big: MutableList<Int> = mutableListOf(-1, -2)
    val many = mutableListOf<Int>()
    for (value in 0 until 1000) many.add(value)
    if (!big.addAll(1, many)) return "bulk answer"
    if (big.size != 1002 || big[0] != -1 || big[1] != 0 || big[1000] != 999 || big[1001] != -2) {
        return "bulk: ${big.size}"
    }
    return "OK"
}
