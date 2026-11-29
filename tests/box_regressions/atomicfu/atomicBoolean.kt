// WITH_ATOMICFU
import kotlinx.atomicfu.atomic

class Latch {
    private val _open = atomic(false)
    private val _armed = atomic(true)

    val open: Boolean
        get() = _open.value

    val armed: Boolean
        get() = _armed.value

    fun release(): Boolean = _open.compareAndSet(false, true)

    fun disarm(): Boolean = _armed.getAndSet(false)

    fun close() {
        _open.value = false
    }

    fun rearm() {
        _armed.lazySet(true)
    }
}

fun box(): String {
    val latch = Latch()
    if (latch.open) return "open before release"
    if (!latch.armed) return "not armed initially"
    if (!latch.release()) return "first release failed"
    if (latch.release()) return "second release succeeded"
    if (!latch.open) return "closed after release"
    if (!latch.disarm()) return "disarm saw false"
    if (latch.disarm()) return "second disarm saw true"
    latch.close()
    if (latch.open) return "open after close"
    latch.rearm()
    if (!latch.armed) return "not armed after rearm"
    return "OK"
}
