class ComparablePair<T : Comparable<T>>(val first: T, val second: T) : Comparable<ComparablePair<T>> {
    override fun compareTo(other: ComparablePair<T>): Int {
        val c = first.compareTo(other.first)
        return if (c != 0) c else second.compareTo(other.second)
    }
}

fun <T : Comparable<T>> genericRangeTo(start: T, endInclusive: T) = start..endInclusive

fun box(): String {
    val r = genericRangeTo(ComparablePair(1, 1), ComparablePair(2, 2))
    if (r.start.first != 1) return "FAIL start"
    if (r.endInclusive.second != 2) return "FAIL end"
    return "OK"
}
