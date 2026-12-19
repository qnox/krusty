// WITH_STDLIB
// WITH_ATOMICFU
// A dependency calls a member of a generic class on the value its reference atomic reads, as
// kotlinx.coroutines' `LockFreeTaskQueue.size` does with the `LockFreeTaskQueueCore` its `_cur`
// atomic holds: the receiver is the atomic's read, with no cast of its own to the class.
// MODULE: lib
// FILE: Holder.kt
package lib

import kotlinx.atomicfu.atomic

class Cell<E>(private val first: E) {
    val count: Int
        get() = if (first == null) 0 else 1

    fun first(): E = first
}

class Holder<E>(first: E) {
    private val _cell = atomic(Cell(first))

    val size: Int
        get() = _cell.value.count

    fun first(): E = _cell.value.first()
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Holder

fun box(): String {
    val holder = Holder("a")
    if (holder.size != 1) return "fail: size ${holder.size}"
    if (holder.first() != "a") return "fail: first ${holder.first()}"
    return "OK"
}
