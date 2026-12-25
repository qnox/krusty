// WITH_STDLIB
// WITH_ATOMICFU
// A dependency member advances an atomic reference through an inline extension of the atomic that
// hands it, as a function reference to a member, to a second extension that loops over it.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop

abstract class Segment<S : Segment<S>>(val id: Long)

class ChannelSegment<E>(id: Long) : Segment<ChannelSegment<E>>(id)

internal inline fun <S : Segment<S>> AtomicRef<S>.findAndMoveForward(
    id: Long,
    startFrom: S,
    noinline create: (Long, S) -> S,
): S {
    while (true) {
        val segment = if (startFrom.id >= id) startFrom else create(id, startFrom)
        if (moveForward(segment)) return segment
    }
}

internal inline fun <S : Segment<S>> AtomicRef<S>.moveForward(to: S): Boolean = loop { current ->
    if (current.id >= to.id) return true
    if (compareAndSet(current, to)) return true
}

private fun <E> createSegment(id: Long, previous: ChannelSegment<E>): ChannelSegment<E> =
    ChannelSegment(id)

class Queue<E> {
    private val end = atomic(ChannelSegment<E>(0))

    fun advance(id: Long): Long = end.findAndMoveForward(id, ChannelSegment(0), ::createSegment).id

    fun current(): Long = end.value.id
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Queue

fun box(): String {
    val queue = Queue<String>()
    if (queue.advance(3) != 3L) return "fail: first"
    if (queue.advance(2) != 2L) return "fail: second"
    return if (queue.current() == 3L) "OK" else "fail: current ${queue.current()}"
}
