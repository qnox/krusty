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

class Pairing {
    operator fun <A, B : A> get(first: B, second: A): A = second

    operator fun <A, B : A> invoke(first: B, second: A): A = second

    fun <A, B : A> pair(first: B, second: A): A = second
}

fun <A, B : Comparable<A>> compareTo(value: B, limit: A) = 1

fun inferredIndex(pairing: Pairing) = pairing[100L, 500]

fun inferredInvoke(pairing: Pairing) = pairing(100L, 500)

fun inferredMember(pairing: Pairing) = pairing.pair(100L, 500)

fun <A, B : A> pairOf(first: B, second: A): A = second

fun inferredTopLevel() = pairOf(100L, 500)

fun inferredBoundCall() = compareTo(5L, 5)

fun box(): String {
    val elapsed: Long = 100L
    if (!hold(elapsed).isLessThan(500)) return "extension"
    if (!below(elapsed, 500)) return "top level"
    val byte: Byte = 1
    if (!below(byte, 2)) return "byte"
    val picked: Long = pick(Comparator<Long> { _, _ -> 0 }, 7)
    if (picked != 7L) return "comparator $picked"
    val pairing = Pairing()
    val results = listOf<Any>(inferredIndex(pairing), inferredInvoke(pairing), inferredMember(pairing), inferredTopLevel())
    for (result in results) if (result !is Long) return "pairing ${result::class.simpleName}"
    return if (inferredBoundCall() == 1) "OK" else "bound call"
}
