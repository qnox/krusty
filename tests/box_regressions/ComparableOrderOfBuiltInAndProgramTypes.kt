// WITH_STDLIB
// `compareTo` through `Comparable` and the library's sorting: every built-in ordered type at its
// own width and signedness, a program class that orders itself, and values of different types.
class Version(val major: Int, val minor: Int) : Comparable<Version> {
    override fun compareTo(other: Version): Int =
        if (major != other.major) major.compareTo(other.major) else minor.compareTo(other.minor)
}

fun <T : Comparable<T>> smallest(values: List<T>): T {
    var best = values[0]
    for (value in values) if (value < best) best = value
    return best
}

fun box(): String {
    if (smallest(listOf("pear", "apple", "fig")) != "apple") return "string"
    if (smallest(listOf(5.toByte(), (-3).toByte(), 7.toByte())) != (-3).toByte()) return "byte"
    if (smallest(listOf(5.toShort(), (-300).toShort())) != (-300).toShort()) return "short"
    if (smallest(listOf(5, -2, 9)) != -2) return "int"
    if (smallest(listOf(5L, -9_000_000_000L, 3L)) != -9_000_000_000L) return "long"
    if (smallest(listOf('q', 'b', 'x')) != 'b') return "char"
    if (smallest(listOf(true, false, true)) != false) return "boolean"
    if (smallest(listOf(1.5f, -0.0f, 0.0f)) != -0.0f) return "float zero"
    if (smallest(listOf(Double.NaN, 3.0, -1.0)) != -1.0) return "double nan"
    if (listOf(2.0, Double.NaN, -0.0, 0.0).sorted().map { it.toString() } != listOf("-0.0", "0.0", "2.0", "NaN")) return "double order"
    if (smallest(listOf(250u.toUByte(), 3u.toUByte())) != 3u.toUByte()) return "ubyte"
    if (smallest(listOf(65000u.toUShort(), 7u.toUShort())) != 7u.toUShort()) return "ushort"
    if (smallest(listOf(4_000_000_000u, 5u)) != 5u) return "uint"
    if (smallest(listOf(18_000_000_000_000_000_000uL, 5uL)) != 5uL) return "ulong"
    if (listOf(250u.toUByte(), 3u.toUByte(), 128u.toUByte()).sorted() != listOf(3u.toUByte(), 128u.toUByte(), 250u.toUByte())) return "ubyte sorted"
    val versions = listOf(Version(2, 1), Version(1, 9), Version(2, 0))
    val sorted = versions.sorted()
    if (sorted.map { "${it.major}.${it.minor}" } != listOf("1.9", "2.0", "2.1")) return "program class"
    if (listOf(3, 1, 2).sortedDescending() != listOf(3, 2, 1)) return "descending"
    if (listOf("b", "a").maxOrNull() != "b" || listOf(1L, 5L).minOrNull() != 1L) return "min max"
    @Suppress("UNCHECKED_CAST")
    val mixed = listOf<Any>(1, "a") as List<Comparable<Any>>
    try {
        mixed[0].compareTo(mixed[1])
        return "mixed types compared"
    } catch (e: ClassCastException) {
    }
    return "OK"
}
