// A call of a library interface member on a receiver that a class of the program, a subclass of one,
// or the library itself implements: each receiver reaches its own implementation, and `null` is not
// taken for any of them.
class Descending : Comparator<Int> {
    override fun compare(a: Int, b: Int): Int = b.compareTo(a)
}

open class ByLength : Comparator<String> {
    override fun compare(a: String, b: String): Int = a.length.compareTo(b.length)
}

class ByLengthThenText : ByLength() {
    override fun compare(a: String, b: String): Int {
        val byLength = super.compare(a, b)
        return if (byLength != 0) byLength else a.compareTo(b)
    }
}

fun <T> order(values: List<T>, comparator: Comparator<in T>): List<T> = values.sortedWith(comparator)

fun nullable(comparator: Comparator<Int>?): Int =
    try {
        comparator!!.compare(1, 2)
    } catch (e: NullPointerException) {
        -100
    }

fun box(): String {
    val numbers = listOf(3, 1, 2)
    if (order(numbers, Descending()) != listOf(3, 2, 1)) return "fail final: ${order(numbers, Descending())}"
    if (order(numbers, naturalOrder()) != listOf(1, 2, 3)) return "fail library: ${order(numbers, naturalOrder())}"
    val words = listOf("bb", "a", "ab", "c")
    if (order(words, ByLength()) != listOf("a", "c", "bb", "ab")) return "fail open: ${order(words, ByLength())}"
    if (order(words, ByLengthThenText()) != listOf("a", "c", "ab", "bb")) return "fail subclass: ${order(words, ByLengthThenText())}"
    if (nullable(null) != -100) return "fail null"
    if (nullable(Descending()) != 1) return "fail direct"
    return "OK"
}
