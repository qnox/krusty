// WITH_STDLIB
// The stdlib's selector sorts inline `compareBy`, whose `Comparator` lambda captures the call's
// crossinline selector and is regenerated at each call. Sorting a list with a comparator sorts a
// copied array through a comparator of `in T`, and `compareValues` compares two values of a
// nullable type parameter after its null tests.
class Ranked<C : Any> {
    fun constant(candidates: Collection<C>): List<C> = candidates.sortedBy { 1 }
}

fun <T : Comparable<T>> smallestFirst(values: List<T?>): List<T?> =
    values.sortedWith { a, b -> compareValues(a, b) }

fun box(): String {
    val words = listOf("ccc", "a", "bb")
    if (words.sortedBy { it.length } != listOf("a", "bb", "ccc")) return "sortedBy"
    if (words.sortedByDescending { it.length } != listOf("ccc", "bb", "a")) return "descending"
    if (words.sortedWith(compareBy { it.last() }) != listOf("a", "bb", "ccc")) return "compareBy"
    if (compareBy<String> { it.length }.compare("bb", "a") <= 0) return "compare"
    if (Ranked<String>().constant(words) != words) return "constant selector"
    if (smallestFirst(listOf(3, null, 1)) != listOf(null, 1, 3)) return "compareValues"
    val longs = listOf(2L, 1L, 3L)
    if (longs.sortedWith(compareByDescending { it }) != listOf(3L, 2L, 1L)) return "descending by"
    return "OK"
}
