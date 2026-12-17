// A lambda converted through a contravariantly projected slot (`Comparator<in T>`) receives its
// parameters in the declaration's erased slot. Its implicit not-null check copies a checked
// parameter to a temporary of that slot before checking it, and only the yielded read narrows it.
// A lambda nested in its body numbers its own parameters and is checked independently.
fun <T> compareWith(comparator: Comparator<in T>, first: T, second: T): Int =
    comparator.compare(first, second)

fun difference(x: Int, y: Int): Int = compareWith<Int>({ a, b -> a - b }, x, y)

fun nested(x: Int, y: Int): Int =
    compareWith<Int>({ a, b -> compareWith<Long>({ c, d -> (c - d).toInt() }, 7L, 4L) + a - b }, x, y)

fun box(): String {
    if (difference(42, 117) >= 0) return "fail: ${difference(42, 117)}"
    if (difference(5, 3) != 2) return "fail: ${difference(5, 3)}"
    return if (nested(5, 3) == 5) "OK" else "fail: ${nested(5, 3)}"
}
