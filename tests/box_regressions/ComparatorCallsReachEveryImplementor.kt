// WITH_STDLIB
// A call of `Comparator.compare` reaches the comparator behind it whoever made it: a class of the
// program, an object expression, a lambda behind `compareBy`, the library's natural and reverse
// order, and one comparator wrapping another. Many implementing classes do not change the answers.
class ByLength : Comparator<String> {
    override fun compare(a: String, b: String): Int = a.length - b.length
}

class ByLast : Comparator<String> {
    override fun compare(a: String, b: String): Int = a.last().compareTo(b.last())
}

class ByFirst : Comparator<String> {
    override fun compare(a: String, b: String): Int = a.first().compareTo(b.first())
}

class Reversing<T>(private val inner: Comparator<T>) : Comparator<T> {
    override fun compare(a: T, b: T): Int = inner.compare(b, a)
}

class Counting<T>(private val inner: Comparator<T>) : Comparator<T> {
    var calls = 0
    override fun compare(a: T, b: T): Int {
        calls++
        return inner.compare(a, b)
    }
}

fun <T> smallest(values: List<T>, order: Comparator<T>): T? = values.minWithOrNull(order)

fun <T> largest(values: List<T>, order: Comparator<T>): T? = values.maxWithOrNull(order)

fun box(): String {
    val words = listOf("pear", "fig", "banana", "kiwi", "apple", "plum")
    if (words.sortedWith(ByLength()).first() != "fig") return "program class"
    if (words.sortedWith(ByLast()).first() != "banana") return "last letter"
    if (words.sortedWith(ByFirst()).first() != "apple") return "first letter"
    if (words.sortedWith(Reversing(ByLength())).first() != "banana") return "reversing program class"
    val counting = Counting(ByLength())
    if (smallest(words, counting) != "fig") return "counting smallest"
    if (counting.calls != words.size - 1) return "counting calls ${counting.calls}"
    if (largest(words, ByLength()) != "banana") return "largest"
    val anonymous = object : Comparator<String> {
        override fun compare(a: String, b: String): Int = b.compareTo(a)
    }
    if (words.sortedWith(anonymous).first() != "plum") return "object expression"
    if (words.sortedWith(compareBy<String> { it.length }.thenBy { it }).first() != "fig") return "compareBy"
    if (words.sortedWith(naturalOrder()).first() != "apple") return "natural order"
    if (words.sortedWith(reverseOrder()).first() != "plum") return "reverse order"
    if (words.sortedWith(Reversing(naturalOrder())).first() != "plum") return "wrapped natural order"
    if (words.sortedWith(Reversing(Reversing(ByFirst()))).first() != "apple") return "wrapped twice"
    val nullable = listOf("b", null, "a")
    if (nullable.sortedWith(nullsFirst<String>(naturalOrder())).first() != null) return "nulls first"
    if (nullable.sortedWith(nullsLast<String>(naturalOrder())).first() != "a") return "nulls last"
    val ints = listOf(3, 1, 2)
    if (ints.sortedWith(Comparator { a, b -> b - a }).first() != 3) return "lambda comparator"
    if (ints.sortedWith(Reversing(Comparator<Int> { a, b -> a - b })).first() != 3) return "wrapped lambda"
    return "OK"
}
