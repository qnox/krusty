// WITH_STDLIB
// WITH_ATOMICFU
// A dependency member that loops over an atomic field of a generic class, and updates it from a
// lambda nested in the loop's lambda, with a non-local return, from another module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop

class Queue<E : Any> {
    private val state = atomic(0L)

    fun addLast(element: E, limit: Long): Int {
        state.loop { current ->
            current.withState { size ->
                if (size >= limit) return 1
                if (state.compareAndSet(current, current + 1)) return 0
            }
        }
    }

    fun size(): Long = state.value
}

inline fun <T> Long.withState(block: (size: Long) -> T): T = block(this)

// MODULE: main(lib)
// FILE: main.kt
import lib.Queue

fun box(): String {
    val queue = Queue<String>()
    if (queue.addLast("e", 2) != 0) return "fail: first"
    if (queue.addLast("e", 2) != 0) return "fail: second"
    if (queue.addLast("e", 2) != 1) return "fail: full"
    return if (queue.size() == 2L) "OK" else "fail: size ${queue.size()}"
}
