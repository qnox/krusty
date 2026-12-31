// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: it reads JDK classes that the other targets' reference compilers reject.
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
    if (heldWrapper(listOf(3, 8, 5)) != 8L) return "held wrapper"
    if (Held(listOf(4L, 9L)).narrowed() != 9) return "held narrowed"
    if (widenedShort(java.util.concurrent.atomic.AtomicReference<Short>(4)) != 5) return "widened short"
    if (widenedInt(java.util.concurrent.atomic.AtomicReference<Int>(5)) != 2.5) return "widened int"
    return "OK"
}
