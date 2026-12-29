// A value of a type parameter bounded by a builtin scalar is read in place by a range: `in`, a
// `when` condition, a loop bound and a loop step take it without copying it to a temporary.
fun <T : Int> inRange(x: T): Boolean = x in 1..3

fun <T : Int> until(x: T): Int {
    var s = 0
    for (i in 0 until x) s += i
    return s
}

fun <T : Int> closed(x: T, y: T): Int {
    var s = 0
    for (i in x..y) s += i
    return s
}

fun <T : Int> stepOnly(x: T): Int {
    var s = 0
    for (i in 0..9 step x) s += i
    for (i in (0..9).step(x)) s += i
    return s
}

fun <T : Int> boundOfRange(a: Int, x: T): Boolean = a in 0 until x && a in x..9

fun <T : Char> whenRange(x: T): Int = when (x) {
    'a' -> 1
    in 'b'..'d' -> 2
    else -> 3
}

fun <T : Long> longRange(x: T): Long {
    var s = 0L
    for (i in x downTo 1L) s += i
    return s
}

fun <T : Byte> byteIn(x: T): Boolean = x in 1..3

fun <T : Int> intInLong(x: T): Boolean = x in 1L..3L

fun <T : UInt> unsignedIn(x: T): Boolean = x in 1u..3u

fun <T : UInt> unsignedUntil(x: T): Int {
    var n = 0
    for (i in 0u until x) n++
    return n
}

fun box(): String {
    if (!inRange(2) || inRange(4)) return "in"
    if (until(4) != 6) return "until"
    if (closed(2, 4) != 9) return "closed"
    if (stepOnly(3) != 36) return "step ${stepOnly(3)}"
    if (boundOfRange(2, 3) || boundOfRange(4, 3)) return "bound"
    if (whenRange('c') != 2 || whenRange('a') != 1 || whenRange('z') != 3) return "when"
    if (longRange(3L) != 6L) return "long"
    if (!byteIn(2.toByte()) || byteIn(4.toByte())) return "byte"
    if (!intInLong(3) || intInLong(0)) return "int in long"
    if (!unsignedIn(1u) || unsignedIn(4u)) return "unsigned in"
    if (unsignedUntil(5u) != 5) return "unsigned until"
    return "OK"
}
