// A type alias occurrence spelled with a use-site projection (`Comparator<in T>`) records the
// projection on its abbreviation too, not only on the expanded type.
fun <T> compareWith(comparator: Comparator<in T>, first: T, second: T): Int =
    comparator.compare(first, second)

fun <T> pass(comparator: Comparator<out T>): Comparator<out T> = comparator

fun box(): String {
    val byLength = Comparator<String> { a, b -> a.length - b.length }
    if (compareWith(byLength, "a", "bb") >= 0) return "fail: compare"
    return if (pass(byLength) === byLength) "OK" else "fail: pass"
}
