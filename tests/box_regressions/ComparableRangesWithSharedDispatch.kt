class Ranked<T : Comparable<T>>(private val value: T) : Comparable<Ranked<T>> {
    override fun compareTo(other: Ranked<T>): Int = value.compareTo(other.value)
}

fun <T : Comparable<T>> between(start: T, endInclusive: T): ClosedRange<T> = start..endInclusive

fun box(): String {
    val text = between("a", "c")
    if ("b" !in text || "d" in text) return "text ordering"

    val zero = between(0.0, 0.0)
    if (-0.0 in zero || 0.0 !in zero) return "signed zero ordering"
    val nan = between(Double.NaN, Double.NaN)
    if (Double.NaN !in nan) return "NaN ordering"

    val ranked = between(Ranked(1), Ranked(3))
    if (Ranked(2) !in ranked || Ranked(4) in ranked) return "program ordering"
    return "OK"
}
