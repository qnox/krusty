// WITH_STDLIB

class Counting(private val n: Int) : Iterable<Int> {
    var iterators = 0
    override fun iterator(): Iterator<Int> {
        iterators++
        return object : Iterator<Int> {
            var next = 0
            override fun hasNext() = next < n
            override fun next() = next++
        }
    }
}

fun sum(items: Iterable<Int>): Int {
    var total = 0
    for (x in items) total += x
    return total
}

fun count(items: Collection<String>): Int {
    var n = 0
    for (s in items) n += s.length
    return n
}

fun box(): String {
    val counting = Counting(5)
    if (sum(counting) != 10) return "FAIL program iterable"
    if (sum(counting) != 10 || counting.iterators != 2) return "FAIL iterator() per loop: ${counting.iterators}"
    if (sum(listOf(1, 2, 3)) != 6) return "FAIL runtime list"
    if (sum(setOf(4, 5)) != 9) return "FAIL runtime set"
    if (sum(1..4) != 10) return "FAIL range"
    if (count(listOf("a", "bc")) != 3) return "FAIL strings"
    return "OK"
}
