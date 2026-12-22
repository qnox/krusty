class Tens : AbstractList<Int>() {
    override val size: Int = 3
    override fun get(index: Int): Int = index * 10
}

class Tags : AbstractSet<String>() {
    override val size: Int = 2
    override fun iterator(): Iterator<String> = listOf("a", "b").iterator()
}

class Countdown(private val from: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = object : Iterator<Int> {
        private var next = from
        override fun hasNext(): Boolean = next > 0
        override fun next(): Int = next--
    }
}

fun box(): String {
    val tens = Tens()
    val tags = Tags()
    if (tens.size != 3 || tags.size != 2) return "Fail size"
    val list: List<String> = listOf("a", "b")
    if (!list.iterator().hasNext()) return "Fail list iterator"
    val set: Set<String> = setOf("a", "b")
    if (!set.iterator().hasNext()) return "Fail set iterator"
    val mutable: MutableList<String> = mutableListOf("a", "b")
    if (!mutable.iterator().hasNext()) return "Fail mutable list iterator"
    var count = 0
    for (element in list) count++
    if (count != 2) return "Fail for over a runtime list: $count"
    if (!tags.contains("b") || tags.contains("c")) return "Fail set contains"
    if (!tens.contains(10) || tens.contains(5)) return "Fail list contains"
    if (tens.indexOf(20) != 2) return "Fail indexOf"
    var total = 0
    for (value in Countdown(3)) total += value
    if (total != 6) return "Fail for over a direct Iterable: $total"
    if (Countdown(3).iterator().next() != 3) return "Fail direct Iterable iterator"
    if (Countdown(3).toList() != listOf(3, 2, 1)) return "Fail direct Iterable toList"
    return "OK"
}
