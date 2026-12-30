// WITH_STDLIB
fun long(initializer: () -> Long?): Long = initializer() ?: -1L

fun <T> T.byte(initializer: () -> Byte): Byte = initializer()

fun unsigned(initializer: () -> ULong): ULong = initializer()

class Holder {
    val start = long { 0 }
    val small = byte { 7 }
    val big = unsigned { 9u }
}

val top = long { 42 }

fun box(): String {
    val holder = Holder()
    val start: Long = holder.start
    val small: Byte = holder.small
    val top: Long = top
    if (start != 0L) return "FAIL start: $start"
    if (small != 7.toByte()) return "FAIL small: $small"
    if (top != 42L) return "FAIL top: $top"
    if (holder.big != 9uL) return "FAIL big: ${holder.big}"
    return checkDefaults()
}

// Defaults of top-level, generic and member functions are checked beside the lambda results.
fun <T> T.withDefault(i: Int = 1, f: (() -> Long?)? = null): Long = (f?.invoke() ?: 0L) + i
class Member { fun mem(i: Int = 2): Int = i }
fun checkDefaults(): String {
    if ("x".withDefault() != 1L) return "FAIL default"
    if (Member().mem() != 2) return "FAIL member default"
    return "OK"
}
