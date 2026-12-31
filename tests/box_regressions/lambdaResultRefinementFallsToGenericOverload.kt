// WITH_STDLIB
import kotlin.math.max

// `maxOf`, `minOf` and their `OrNull` forms are `@OverloadResolutionByLambdaReturnType`: the
// `Double` and `Float` forms refine only when the lambda produces that type, and an `Int` result
// leaves the generic `Comparable` form, whether the receiver is written or implicit.
fun List<String>.widest(minimum: Int = 80): Int {
    val longest = maxOfOrNull { it.length } ?: 0
    return max(longest, minimum) + 4
}

fun List<String>.implicitMax(): Int = maxOf { it.length }

fun List<String>.implicitMin(): Int = minOf { it.length }

fun List<String>.implicitMaxOrNull(): Int = maxOfOrNull { it.length } ?: -1

fun List<String>.implicitMinOrNull(): Int? = minOfOrNull { it.length }

fun explicitMax(values: List<String>): Int = values.maxOf { it.length }

fun List<String>.implicitDouble(): Double = maxOf { it.length.toDouble() }

fun box(): String {
    if (listOf("ab", "c").widest(1) != 6) return "widest"
    val words = listOf("ab", "cdef")
    if (words.implicitMax() != 4 || words.implicitMin() != 2) return "implicit"
    if (words.implicitMaxOrNull() != 4 || words.implicitMinOrNull() != 2) return "implicit or null"
    if (explicitMax(words) != 4) return "explicit"
    if (words.implicitDouble() != 4.0) return "double"
    if (emptyList<String>().widest(1) != 5) return "empty"
    return "OK"
}
