// WITH_ATOMICFU
import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.AtomicLong
import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic

class Counter {
    private val total = atomic(0)
    private val big = atomic(1L)
    private val last = atomic<String?>(null)

    fun add(delta: Int): Int = total.advance(delta)

    fun double(): Long = big.scale(2)

    fun rename(next: String): String? = last.exchange(next)

    fun current(): Int = total.value

    fun reset(next: Int): String = total.resetTo(next)
}

private inline fun AtomicInt.advance(delta: Int): Int {
    while (true) {
        val current = value
        if (compareAndSet(current, current + delta)) return current + delta
    }
}

private inline fun AtomicLong.scale(factor: Long): Long {
    val current = value
    value = current * factor
    return value
}

private inline fun <T> AtomicRef<T>.exchange(next: T): T {
    while (true) {
        val current = value
        if (compareAndSet(current, next)) return current
    }
}

private inline fun AtomicInt.resetTo(next: Int): String =
    try {
        check(next >= 0) { "negative $next" }
        value = next
        "reset"
    } catch (e: IllegalStateException) {
        e.message ?: "no message"
    }

fun box(): String {
    val counter = Counter()
    if (counter.add(2) != 2) return "fail: add 2"
    if (counter.add(3) != 5) return "fail: add 3"
    if (counter.current() != 5) return "fail: current"
    if (counter.double() != 2L) return "fail: double 1"
    if (counter.double() != 4L) return "fail: double 2"
    if (counter.rename("a") != null) return "fail: rename a"
    if (counter.rename("b") != "a") return "fail: rename b"
    if (counter.reset(-1) != "negative -1") return "fail: reset -1"
    if (counter.current() != 5) return "fail: current after reset -1"
    if (counter.reset(9) != "reset") return "fail: reset 9"
    if (counter.current() != 9) return "fail: current after reset 9"
    return "OK"
}
