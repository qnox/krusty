class Counting(private val items: List<Int>) : AbstractCollection<Int>() {
    var asked = ""
    override val size: Int get() { asked += "size "; return items.size }
    override fun iterator(): Iterator<Int> {
        asked += "iterator "
        val inner = items.iterator()
        return object : Iterator<Int> {
            override fun hasNext(): Boolean { asked += "hasNext "; return inner.hasNext() }
            override fun next(): Int { asked += "next "; return inner.next() }
        }
    }
}

class Failing : AbstractCollection<Int>() {
    override val size: Int get() = 2
    override fun iterator(): Iterator<Int> = throw IllegalStateException("no iterator")
}

fun box(): String {
    val constructed = Counting(listOf(5, 6))
    val copy = ArrayList(constructed)
    val converted = Counting(listOf(5, 6))
    val mutable = converted.toMutableList()
    val appended = Counting(listOf(5, 6))
    val target = mutableListOf(1)
    target.addAll(appended)
    val inserted = Counting(listOf(5, 6))
    target.addAll(0, inserted)
    val refused = mutableListOf(1)
    val failure = try {
        refused.addAll(Failing())
        "no failure"
    } catch (e: IllegalStateException) {
        e.message
    }
    return "ArrayList(c) ${constructed.asked}$copy; toMutableList ${converted.asked}$mutable; " +
        "addAll ${appended.asked}; addAll at ${inserted.asked}$target; " +
        "failing iterator: $failure, size ${refused.size}"
}
