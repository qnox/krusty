fun <T> applyIt(t: T, f: (T) -> Int): Int = f(t)
fun <E> count(vararg values: E): Int = values.size

fun box(): String {
    val nested = applyIt(arrayOf(arrayOf("a")), ::count)
    val flat = applyIt(arrayOf("a"), ::count)
    return if (nested == 1 && flat == 1) "OK" else "FAIL"
}
