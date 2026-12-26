fun intValue(n: Int) = n
fun longValue(n: Long) = n
fun byteValue(n: Byte) = n
fun shortValue(n: Short) = n
fun charValue(n: Char) = n
fun booleanValue(n: Boolean) = n

fun box(): String {
    // The overflowing quotient wraps and its remainder is zero, as on the JVM.
    if (intValue(Int.MIN_VALUE) / intValue(-1) != Int.MIN_VALUE) return "Int MIN / -1"
    if (intValue(Int.MIN_VALUE) % intValue(-1) != 0) return "Int MIN % -1"
    if (longValue(Long.MIN_VALUE) / longValue(-1L) != Long.MIN_VALUE) return "Long MIN / -1"
    if (longValue(Long.MIN_VALUE) % longValue(-1L) != 0L) return "Long MIN % -1"
    if (intValue(7) / intValue(-1) != -7) return "7 / -1"
    if (intValue(-7) / intValue(2) != -3) return "-7 / 2"
    if (intValue(-7) % intValue(2) != -1) return "-7 % 2"
    if (intValue(7) % intValue(-3) != 1) return "7 % -3"
    if (longValue(-9_000_000_000L) / longValue(7L) != -1_285_714_285L) return "long quotient"
    if (longValue(-9_000_000_000L) % longValue(7L) != -5L) return "long remainder"
    if (longValue(5L) / longValue(-1L) != -5L) return "5L / -1L"

    // compareTo answers -1, 0 or 1 at every width, with Char and Boolean ordered as unsigned.
    if (intValue(3).compareTo(intValue(5)) != -1) return "Int <"
    if (intValue(5).compareTo(intValue(5)) != 0) return "Int =="
    if (intValue(Int.MAX_VALUE).compareTo(intValue(Int.MIN_VALUE)) != 1) return "Int extremes"
    if (longValue(Long.MIN_VALUE).compareTo(longValue(Long.MAX_VALUE)) != -1) return "Long extremes"
    if (longValue(-1L).compareTo(longValue(0L)) != -1) return "Long negative"
    if (byteValue(-1).compareTo(byteValue(1)) != -1) return "Byte negative"
    if (byteValue(127).compareTo(byteValue(-128)) != 1) return "Byte extremes"
    if (shortValue(-300).compareTo(shortValue(200)) != -1) return "Short negative"
    if (charValue('\uFFFF').compareTo(charValue('a')) != 1) return "Char high"
    if (charValue('a').compareTo(charValue('a')) != 0) return "Char equal"
    if (booleanValue(false).compareTo(booleanValue(true)) != -1) return "Boolean"
    if (booleanValue(true).compareTo(booleanValue(true)) != 0) return "Boolean equal"
    val sorted = listOf(5L, -3L, 9L, 0L, Long.MIN_VALUE).sortedWith { a, b -> a.compareTo(b) }
    if (sorted != listOf(Long.MIN_VALUE, -3L, 0L, 5L, 9L)) return "sorted $sorted"

    // An exception raised in a `try` that has a `finally` is still the one in flight afterwards.
    var seen = ""
    try {
        try {
            throw IllegalStateException("inner")
        } finally {
            seen += "finally;"
        }
    } catch (e: IllegalStateException) {
        seen += e.message
    }
    if (seen != "finally;inner") return "finally $seen"
    return "OK"
}
