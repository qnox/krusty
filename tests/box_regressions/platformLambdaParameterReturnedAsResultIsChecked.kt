// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a `java.util.Comparator` lambda parameter is a platform type; only Java interop
// PLATFORM-SPECIFIC: yields one, so the implicit not-null check on the lambda result is JVM only.
import java.util.Comparator

fun compareWith(c: Comparator<Int>, x: Int, y: Int): Int = c.compare(x, y)

fun first(x: Int) = compareWith({ p, _ -> p }, x, 1)

fun second(x: Int) = compareWith({ _, q -> q }, x, 1)

fun afterStatement(x: Int) = compareWith({ p, q ->
    val unused = x + 1
    q
}, x, 1)

fun box(): String {
    if (first(5) != 5) return "fail first"
    if (second(5) != 1) return "fail second"
    if (afterStatement(5) != 1) return "fail afterStatement"
    return "OK"
}
