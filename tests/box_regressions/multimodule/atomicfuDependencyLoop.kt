// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's valued function whose body ends in atomicfu's `loop`, which returns `Nothing`
// and leaves only through the returns of its lambda, from another module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop

class Tickets(private val limit: Int) {
    private val next = atomic(0)

    fun take(): Int {
        next.loop { current ->
            if (current >= limit) return -1
            if (next.compareAndSet(current, current + 1)) return current
        }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Tickets

fun box(): String {
    val tickets = Tickets(2)
    if (tickets.take() != 0) return "fail: first"
    if (tickets.take() != 1) return "fail: second"
    if (tickets.take() != -1) return "fail: exhausted"
    return "OK"
}
