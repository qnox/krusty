class Holder<T>(val actual: T)

fun <T> hold(actual: T): Holder<T> = Holder(actual)

fun <A, B : Comparable<A>> Holder<B>.isLessThan(other: A): Boolean = actual < other

fun <A, B : Comparable<A>> below(value: B, limit: A): Boolean = value < limit

fun <T> pick(comparator: Comparator<T>, value: T): T = value

class Table {
    operator fun <A, B : Comparable<A>> get(value: B, limit: A): Boolean = value < limit
}

class Rows {
    operator fun <A, B : Comparable<A>> get(value: B, vararg limits: A): Boolean =
        value < limits[limits.size - 1]
}

fun box(): String {
    val elapsed: Long = 100L
    if (!hold(elapsed).isLessThan(500)) return "extension"
    if (!below(elapsed, 500)) return "top level"
    val byte: Byte = 1
    if (!below(byte, 2)) return "byte"
    val picked: Long = pick(Comparator<Long> { _, _ -> 0 }, 7)
    return if (picked == 7L) "OK" else "comparator $picked"
}
