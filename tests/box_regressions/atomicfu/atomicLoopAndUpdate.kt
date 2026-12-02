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
    return "OK"
}
