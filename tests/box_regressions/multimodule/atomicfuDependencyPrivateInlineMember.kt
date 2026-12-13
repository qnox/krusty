// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's open class has a private inline member that updates an atomic field through
// atomicfu's `update` and `loop`, from public members that pass it a lambda.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.updateAndGet

open class Channel<E : Any> {
    private val status = atomic(0L)

    private inline fun advance(onFirst: () -> Unit): Long {
        val updated = status.updateAndGet { current -> current + 1 }
        if (updated == 1L) onFirst()
        return updated
    }

    fun send(log: StringBuilder): Long = advance { log.append("first;") }

    fun count(): Long = status.value
}

class Buffered : Channel<String>()

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    val channel = Buffered()
    val log = StringBuilder()
    if (channel.send(log) != 1L) return "fail: first send"
    if (channel.send(log) != 2L) return "fail: second send"
    if (log.toString() != "first;") return "fail: log $log"
    return if (channel.count() == 2L) "OK" else "fail: count ${channel.count()}"
}
