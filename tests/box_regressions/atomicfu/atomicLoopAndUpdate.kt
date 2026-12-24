// WITH_ATOMICFU
import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop
import kotlinx.atomicfu.update
import kotlinx.atomicfu.getAndUpdate
import kotlinx.atomicfu.updateAndGet

class Tickets {
    private val next = atomic(0)
    private val name = atomic<String?>(null)
    private val total = atomic(0L)
    private val boxed = atomic<Int>(1000)

    fun take(limit: Int): Int {
        next.loop { current ->
            if (current >= limit) return -1
            if (next.compareAndSet(current, current + 1)) return current
        }
    }

    fun rename(suffix: String) = name.update { (it ?: "") + suffix }
    fun bump(): Long = total.getAndUpdate { it + 2 }
    fun grow(): Long = total.updateAndGet { it * 3 }
    fun named(): String? = name.value

    // A primitive in a reference atomic is compared by the identity of the box the field holds.
    fun advance(): Int = boxed.updateAndGet { it + 1000 }
}

fun box(): String {
    val t = Tickets()
    if (t.take(2) != 0) return "take 0"
    if (t.take(2) != 1) return "take 1"
    if (t.take(2) != -1) return "take limit"
    t.rename("a"); t.rename("b")
    if (t.named() != "ab") return "rename ${t.named()}"
    if (t.bump() != 0L) return "bump"
    if (t.grow() != 6L) return "grow"
    if (t.advance() != 2000) return "advance"
    if (t.advance() != 3000) return "advance again"
    return "OK"
}
