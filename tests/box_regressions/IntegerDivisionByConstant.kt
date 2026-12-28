// A constant divisor may be divided by without the division instruction. Every answer must still be
// the one the same divisor gives when only the run knows it.
fun quotient(a: Int, b: Int) = a / b
fun remainder(a: Int, b: Int) = a % b
fun quotient(a: Long, b: Long) = a / b
fun remainder(a: Long, b: Long) = a % b

fun ints(a: Int): String? {
    if (a / 1 != quotient(a, 1) || a % 1 != remainder(a, 1)) return "1"
    if (a / -1 != quotient(a, -1) || a % -1 != remainder(a, -1)) return "-1"
    if (a / 2 != quotient(a, 2) || a % 2 != remainder(a, 2)) return "2"
    if (a / 3 != quotient(a, 3) || a % 3 != remainder(a, 3)) return "3"
    if (a / -3 != quotient(a, -3) || a % -3 != remainder(a, -3)) return "-3"
    if (a / 7 != quotient(a, 7) || a % 7 != remainder(a, 7)) return "7"
    if (a / -8 != quotient(a, -8) || a % -8 != remainder(a, -8)) return "-8"
    if (a / 641 != quotient(a, 641) || a % 641 != remainder(a, 641)) return "641"
    if (a / Int.MIN_VALUE != quotient(a, Int.MIN_VALUE)) return "quotient by MIN"
    if (a % Int.MIN_VALUE != remainder(a, Int.MIN_VALUE)) return "remainder by MIN"
    return null
}

fun longs(a: Long): String? {
    if (a / 1 != quotient(a, 1L) || a % 1 != remainder(a, 1L)) return "1"
    if (a / -1 != quotient(a, -1L) || a % -1 != remainder(a, -1L)) return "-1"
    if (a / 3 != quotient(a, 3L) || a % 3 != remainder(a, 3L)) return "3"
    if (a / -7 != quotient(a, -7L) || a % -7 != remainder(a, -7L)) return "-7"
    if (a / 16 != quotient(a, 16L) || a % 16 != remainder(a, 16L)) return "16"
    if (a / 1000000007L != quotient(a, 1000000007L)) return "quotient by a large prime"
    if (a % 1000000007L != remainder(a, 1000000007L)) return "remainder by a large prime"
    if (a / Long.MIN_VALUE != quotient(a, Long.MIN_VALUE)) return "quotient by MIN"
    if (a % Long.MIN_VALUE != remainder(a, Long.MIN_VALUE)) return "remainder by MIN"
    return null
}

fun box(): String {
    for (a in listOf(0, 1, -1, 2, -2, 6, -7, 100, -100, 123456789, Int.MAX_VALUE, Int.MIN_VALUE, Int.MIN_VALUE + 1)) {
        ints(a)?.let { return "Int $a by $it" }
    }
    for (a in listOf(0L, 1L, -1L, 6L, -7L, 1000000007L, -123456789012345L, Long.MAX_VALUE, Long.MIN_VALUE, Long.MIN_VALUE + 1)) {
        longs(a)?.let { return "Long $a by $it" }
    }
    if (ints(Int.MIN_VALUE) != null) return "Int MIN"
    val small: Byte = -100
    if (small / 3 != quotient(-100, 3) || small % 3 != remainder(-100, 3)) return "Byte"
    return "OK"
}
