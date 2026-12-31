// WITH_STDLIB
// MODULE: lib
package repeat.lib

operator fun Char.times(count: Long): String {
    val sb = StringBuilder()
    for (i in 0 until count) sb.append(this)
    return sb.toString()
}

fun sumTo(n: Long): Long {
    var total = 0L
    for (i in 1..n) total += i
    return total
}

fun tail(from: Long, size: Int): Long {
    var total = 0L
    for (i in from..<size) total += i
    return total
}

fun countDown(from: Int, to: Long): Long {
    var total = 0L
    for (i in from downTo to) total += i
    return total
}

// MODULE: main(lib)
import repeat.lib.*

fun box(): String {
    if ('x' * 3L != "xxx") return "FAIL times: ${'x' * 3L}"
    if (sumTo(4L) != 10L) return "FAIL sumTo: ${sumTo(4L)}"
    if (tail(2L, 5) != 9L) return "FAIL tail: ${tail(2L, 5)}"
    if (countDown(4, 2L) != 9L) return "FAIL countDown: ${countDown(4, 2L)}"
    return "OK"
}
