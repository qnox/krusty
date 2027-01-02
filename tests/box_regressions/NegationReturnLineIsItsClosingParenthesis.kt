// WITH_STDLIB

fun big(x: Int): Boolean = x > 1

fun negated(x: Int): Boolean =
    !(
        big(x)
    )

fun negatedCall(x: Int): Boolean =
    !big(
        x
    )

fun minus(x: Int): Int =
    -(
        x + 1
    )

fun box(): String {
    if (negated(2)) return "fail negated"
    if (!negated(0)) return "fail negated zero"
    if (negatedCall(2)) return "fail call"
    if (minus(1) != -2) return "fail minus"
    return "OK"
}
