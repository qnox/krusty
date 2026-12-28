// A SAM constructor handed to a generic call takes its type argument from the parameter it fills.
// A function with an inferred return type is typed before its body is checked, and the lambda
// of `Comparator { a, b -> ... }` must already see `String`, not the interface's own `T`.
fun byLength(l: List<String>) = l.sortedWith(Comparator { a, b -> a.length - b.length })
fun byValue(l: List<Long>) = l.sortedWith(Comparator { a, b -> a.compareTo(b) })

fun box(): String {
    val s = byLength(listOf("ccc", "a", "bb"))
    if (s != listOf("a", "bb", "ccc")) return "length $s"
    val n = byValue(listOf(5L, -3L, 9L))
    if (n != listOf(-3L, 5L, 9L)) return "value $n"
    return "OK"
}
