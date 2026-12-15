// WITH_STDLIB
// WITH_ATOMICFU
// A dependency asserts a read of its nullable reference atomic non-null, as kotlinx.coroutines'
// `EventLoopImplBase.scheduleImpl` does with `_delayed.value!!` after initializing the atomic
// in an elvis's `run { }`, and as a plain read of an atomic another call has set.
// MODULE: lib
// FILE: Loop.kt
package lib

import kotlinx.atomicfu.atomic

class Queue(val now: Long)

class Loop {
    private val _delayed = atomic<Queue?>(null)
    private val _name = atomic<String?>(null)

    fun schedule(now: Long): Long {
        val queue = _delayed.value ?: run {
            _delayed.compareAndSet(null, Queue(now))
            _delayed.value!!
        }
        return queue.now
    }

    fun rename(name: String) {
        _name.value = name
    }

    fun nameLength(): Int = _name.value!!.length
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Loop

fun box(): String {
    val loop = Loop()
    if (loop.schedule(7L) != 7L) return "fail: first schedule"
    if (loop.schedule(9L) != 7L) return "fail: second schedule"
    loop.rename("loop")
    if (loop.nameLength() != 4) return "fail: name length"
    val unnamed = Loop()
    try {
        unnamed.nameLength()
        return "fail: no NullPointerException"
    } catch (expected: NullPointerException) {
    }
    return "OK"
}
