// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's class private to its file has private inline members that update an atomic field
// through atomicfu's `updateAndGet` and `getAndUpdate`, called from its other members with a lambda,
// one of them leaving a defaulted parameter out.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.getAndUpdate
import kotlinx.atomicfu.updateAndGet

private class Counter {
    private val status = atomic(0L)

    private inline fun advance(onFirst: () -> Unit): Long {
        val updated = status.updateAndGet { current -> current + 1 }
        if (updated == 1L) onFirst()
        return updated
    }

    private inline fun take(step: Long, scale: Long = 1L): Long =
        status.getAndUpdate { current -> current + step * scale }

    fun send(log: StringBuilder): Long = advance { log.append("first;") }

    fun skip(step: Long): Long = take(step)

    fun count(): Long = status.value
}

class Facade {
    private val counter = Counter()

    fun send(log: StringBuilder): Long = counter.send(log)

    fun skip(step: Long): Long = counter.skip(step)

    fun count(): Long = counter.count()
}

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    val facade = Facade()
    val log = StringBuilder()
    if (facade.send(log) != 1L) return "fail: first send"
    if (facade.send(log) != 2L) return "fail: second send"
    if (log.toString() != "first;") return "fail: log $log"
    if (facade.skip(5) != 2L) return "fail: skip"
    return if (facade.count() == 7L) "OK" else "fail: count ${facade.count()}"
}
