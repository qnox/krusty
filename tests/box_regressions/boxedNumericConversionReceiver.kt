// A numeric conversion of a platform-typed boxed receiver (a lambda parameter of a generic
// Java-style parameter) unboxes the value through its own scalar, then converts it.
// A value already held as its own wrapper converts through that wrapper's accessor, and an operand
// an operator widens (no conversion call) unboxes straight to the operator's type.
fun heldWrapper(l: List<Int>): Long {
    val m = java.util.Collections.max(l)
    return m.toLong()
}

class Held(l: List<Long>) {
    private val m = java.util.Collections.max(l)
    fun narrowed() = m.toInt()
}

fun widenedShort(m: java.util.concurrent.atomic.AtomicReference<Short>): Int = m.get() + 1

fun widenedInt(m: java.util.concurrent.atomic.AtomicReference<Int>): Double = m.get() / 2.0

fun box(): String {
    val l = listOf(5L, -3L, 9L).sortedWith { a, b -> a.toInt().compareTo(b.toInt()) }
    if (l != listOf(-3L, 5L, 9L)) return "Long.toInt $l"
    val i = listOf(5, -3, 9).sortedWith { a, b -> a.toLong().compareTo(b.toLong()) }
    if (i != listOf(-3, 5, 9)) return "Int.toLong $i"
    val d = listOf(2.9, -3.5, 9.1).sortedWith { a, b -> a.toInt().compareTo(b.toInt()) }
    if (d != listOf(-3.5, 2.9, 9.1)) return "Double.toInt $d"
    val s = listOf(70000L, 5L).sortedWith { a, b -> a.toShort().compareTo(b.toShort()) }
    if (s != listOf(5L, 70000L)) return "Long.toShort $s"
    val h = listOf(7L, 2L).sortedWith { a, b -> a.toDouble().compareTo(b.toDouble()) }
    if (h != listOf(2L, 7L)) return "Long.toDouble $h"
    if (heldWrapper(listOf(3, 8, 5)) != 8L) return "held wrapper"
    if (Held(listOf(4L, 9L)).narrowed() != 9) return "held narrowed"
    if (widenedShort(java.util.concurrent.atomic.AtomicReference<Short>(4)) != 5) return "widened short"
    if (widenedInt(java.util.concurrent.atomic.AtomicReference<Int>(5)) != 2.5) return "widened int"
    return "OK"
}
