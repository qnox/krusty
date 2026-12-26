// WITH_STDLIB
// A nested producer whose own variable stays open is solved by the outer variable the expected
// result bounds from below: `nullsFirst(naturalOrder())` as a `Comparator<in String?>` takes
// `T = String` from `Comparator<T?>`, not the bottom type of an input-only position.

fun <T> sortedByOrder(values: List<T>, order: Comparator<in T>): List<T> = values.sortedWith(order)

fun nullsFirstOrder(): Comparator<in String?> = nullsFirst(naturalOrder())

fun box(): String {
    val values = listOf("b", null, "a")
    if (values.sortedWith(nullsFirst(naturalOrder())) != listOf(null, "a", "b")) return "sortedWith"
    if (sortedByOrder(values, nullsFirst(naturalOrder())) != listOf(null, "a", "b")) return "parameter"
    if (values.sortedWith(nullsFirstOrder()) != listOf(null, "a", "b")) return "declared"
    if (values.sortedWith(nullsLast(naturalOrder())) != listOf("a", "b", null)) return "nulls last"
    return "OK"
}
