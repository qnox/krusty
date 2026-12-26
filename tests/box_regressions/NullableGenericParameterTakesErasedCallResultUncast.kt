class Link

class Pair2<T>(val a: T?, val b: T?)

fun <T> one(x: T?): Pair2<T> = Pair2(x, null)

fun <T> two(x: T): Pair2<T> = Pair2(x, null)

fun <R> compute(block: () -> R): R = block()

fun nullable() = one(compute { Link() })

fun nonNull() = two(compute { Link() })

fun box(): String {
    if (nullable().a == null) return "nullable"
    if (nonNull().a == null) return "non-null"
    return "OK"
}
