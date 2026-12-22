// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a `java.util.Comparator` lambda parameter is a platform type; only Java interop
// PLATFORM-SPECIFIC: yields one, and kotlinc then calls `Object.hashCode` on the boxed reference.
import java.util.Comparator

fun compareWith(c: Comparator<Int>, x: Int, y: Int): Int = c.compare(x, y)

fun hashOfFirst(x: Int) = compareWith({ p, _ -> p.hashCode() }, x, 1)

fun hashOfSecond(x: Int) = compareWith({ _, q -> q.hashCode() }, x, 7)

fun plainHash(x: Int) = x.hashCode()

fun box(): String {
    if (hashOfFirst(42) != 42) return "fail first"
    if (hashOfSecond(0) != 7) return "fail second"
    if (plainHash(5) != 5) return "fail plain"
    return "OK"
}
