// WITH_STDLIB
// The library's `Comparable`, `CharSequence`, `StringBuilder`, `ArrayList`, `HashMap` and
// `RandomAccess` are classifiers whose instances the runtime also makes. A class of the program
// that implements one, and an instance the runtime made, answer the same type checks, and a class
// of the program is ordered by its own `compareTo`, not by the runtime's.
class Version(val major: Int, val minor: Int) : Comparable<Version> {
    override fun compareTo(other: Version): Int =
        if (major != other.major) other.major - major else other.minor - minor
}

class Letters(private val text: String) : CharSequence {
    override val length: Int get() = text.length
    override fun get(index: Int): Char = text[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = text.subSequence(startIndex, endIndex)
}

fun isComparable(value: Any?): Boolean = value is Comparable<*>
fun isCharSequence(value: Any?): Boolean = value is CharSequence

fun box(): String {
    val values: List<Any> = listOf(1, 2L, 'c', 1.5, "s", Version(1, 0), StringBuilder("b"), Letters("l"), ArrayList<Int>(), HashMap<Int, Int>())
    // `StringBuilder` is `Comparable` on a JDK from 11 on and not on Native, so its answer is left
    // out; every other value answers the same on both.
    val comparable = values.filter { it !is StringBuilder }.map { isComparable(it) }
    if (comparable != listOf(true, true, true, true, true, true, false, false, false)) return "comparable: $comparable"
    val text = values.map { isCharSequence(it) }
    if (text != listOf(false, false, false, false, true, false, true, true, false, false)) return "char sequence: $text"
    if (values[8] !is RandomAccess) return "ArrayList is not RandomAccess"
    if (values[9] is RandomAccess) return "HashMap is RandomAccess"
    if (values[8] !is ArrayList<*>) return "ArrayList is not an ArrayList"
    if (values[9] !is HashMap<*, *>) return "HashMap is not a HashMap"
    if (values[6] !is StringBuilder) return "StringBuilder is not a StringBuilder"
    if (values[5] is ArrayList<*>) return "Version is an ArrayList"

    // The program's own order, reached through the library's `Comparable`.
    val versions = listOf(Version(1, 2), Version(3, 0), Version(1, 10), Version(2, 5))
    val sorted = versions.sorted().map { "${it.major}.${it.minor}" }
    if (sorted != listOf("3.0", "2.5", "1.10", "1.2")) return "sorted: $sorted"
    if (maxOf(Version(1, 0), Version(2, 0)).major != 1) return "maxOf picked the runtime order"
    val boxed = listOf(5, 3, 9).sorted()
    if (boxed != listOf(3, 5, 9)) return "boxed ints: $boxed"
    return "OK"
}
