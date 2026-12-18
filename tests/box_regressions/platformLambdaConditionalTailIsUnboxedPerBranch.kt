// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a `java.util.Comparator` lambda parameter is a platform type; only Java interop
// PLATFORM-SPECIFIC: yields one, so the per-branch not-null check on the lambda result is JVM only.
import java.util.Comparator

fun compareWith(c: Comparator<Int>, x: Int, y: Int): Int = c.compare(x, y)

fun mixedIf(x: Int) = compareWith({ _, q -> if (x > 0) 1 else q }, x, 7)

fun bothPlatform(x: Int) = compareWith({ p, q -> if (x > 0) p else q }, x, 7)

fun mixedWhen(x: Int) = compareWith({ p, q ->
    when {
        x > 10 -> 10
        x > 0 -> p
        else -> q
    }
}, x, 7)

fun arithmetic(x: Int) = compareWith({ p, q -> (if (x > 0) p else q) + 1 }, x, 7)

fun box(): String {
    if (mixedIf(5) != 1) return "fail mixedIf then"
    if (mixedIf(-5) != 7) return "fail mixedIf else"
    if (bothPlatform(5) != 5) return "fail bothPlatform then"
    if (bothPlatform(-5) != 7) return "fail bothPlatform else"
    if (mixedWhen(20) != 10) return "fail mixedWhen constant"
    if (mixedWhen(5) != 5) return "fail mixedWhen platform"
    if (mixedWhen(-5) != 7) return "fail mixedWhen else"
    if (arithmetic(5) != 6) return "fail arithmetic"
    return "OK"
}
