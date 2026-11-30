// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's Int and reference atomics, updated through its inline atomic extensions, a
// property whose accessors read and write an atomic of an interface type, and the Boolean and
// reference atomics of a private nested class, from another module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic

interface Handle {
    fun id(): Int
}

class Counter {
    private val total = atomic(0)
    private val last = atomic<String?>(null)

    fun add(delta: Int): Int = total.advance(delta)

    fun next(): Int = total.incrementAndGet()

    fun rename(next: String): String? = last.exchange(next)
}

class Holder {
    private val _handle = atomic<Handle?>(null)

    var handle: Handle?
        get() = _handle.value
        set(value) {
            _handle.value = value
        }
}

internal inline fun AtomicInt.advance(delta: Int): Int {
    while (true) {
        val current = value
        if (compareAndSet(current, current + delta)) return current + delta
    }
}

internal inline fun <T> AtomicRef<T>.exchange(next: T): T {
    while (true) {
        val current = value
        if (compareAndSet(current, next)) return current
    }
}

class Registry {
    private val tail = Entry()

    fun complete(cause: String): Boolean = tail.complete(cause)

    fun cause(): String? = tail.cause

    private class Entry {
        private val _done = atomic(false)
        private val _cause = atomic<String?>(null)

        val cause: String?
            get() = _cause.value

        fun complete(cause: String): Boolean {
            if (!_done.compareAndSet(false, true)) return false
            _cause.value = cause
            return true
        }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Counter
import lib.Handle
import lib.Holder
import lib.Registry

fun box(): String {
    val counter = Counter()
    if (counter.add(2) != 2) return "fail: add 2"
    if (counter.add(3) != 5) return "fail: add 3"
    if (counter.next() != 6) return "fail: next"
    if (counter.rename("a") != null) return "fail: rename a"
    if (counter.rename("b") != "a") return "fail: rename b"
    val holder = Holder()
    if (holder.handle != null) return "fail: initial handle"
    holder.handle = object : Handle {
        override fun id(): Int = 7
    }
    if (holder.handle?.id() != 7) return "fail: handle ${holder.handle?.id()}"
    val registry = Registry()
    if (!registry.complete("first")) return "fail: complete first"
    if (registry.complete("second")) return "fail: complete second"
    if (registry.cause() != "first") return "fail: cause ${registry.cause()}"
    return "OK"
}
