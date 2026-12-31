// WITH_STDLIB
fun take(comparator: Comparator<in String?>): Int = comparator.compare(null, "a")

fun box(): String {
    val list: List<String?> = listOf("b", null, "a")
    val first = list.sortedWith(nullsFirst(naturalOrder()))
    if (first != listOf(null, "a", "b")) return "first: $first"
    val last = list.sortedWith(nullsLast(reverseOrder()))
    if (last != listOf("b", "a", null)) return "last: $last"
    val projected: Comparator<in String?> = nullsFirst(naturalOrder())
    if (projected.compare(null, "a") >= 0) return "projected"
    if (take(nullsFirst(naturalOrder())) >= 0) return "argument"
    return "OK"
}
