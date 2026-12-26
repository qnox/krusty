// WITH_ATOMICFU
import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic

class Counter {
    private val total = atomic(0)
    private val slots = atomic<String?>(null)

    fun raise(to: Int): Boolean = total.raiseTo(to)

    fun raiseInLambda(to: Int): Boolean = total.raiseWithin(to)

    fun rename(next: String): Boolean = slots.replaceWith(next)

    fun current(): Int = total.value
}

private inline fun AtomicInt.raiseTo(to: Int): Boolean = advanceTo(to)

private inline fun AtomicInt.raiseWithin(to: Int): Boolean = run { advanceTo(to) }

private inline fun AtomicInt.advanceTo(to: Int): Boolean {
    while (true) {
        val current = value
        if (current >= to) return false
        if (compareAndSet(current, to)) return true
    }
}

private inline fun AtomicRef<String?>.replaceWith(next: String): Boolean = swapIn(next)

private inline fun AtomicRef<String?>.swapIn(next: String): Boolean {
    while (true) {
        val current = value
        if (current == next) return false
        if (compareAndSet(current, next)) return true
    }
}

fun box(): String {
    val counter = Counter()
    if (!counter.raise(3)) return "fail: first raise"
    if (counter.raise(2)) return "fail: lower raise"
    if (counter.raiseInLambda(3)) return "fail: lambda lower raise"
    if (!counter.raiseInLambda(4)) return "fail: lambda raise"
    if (counter.current() != 4) return "fail: current ${counter.current()}"
    if (!counter.rename("a")) return "fail: first rename"
    if (counter.rename("a")) return "fail: repeated rename"
    return "OK"
}
