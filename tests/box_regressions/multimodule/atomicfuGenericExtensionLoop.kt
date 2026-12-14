// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's extension function of an atomic reference, whose body is atomicfu's `loop` on
// its receiver, called on an atomic property of the dependency's class from another module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop

class Cursor(private val limit: Int) {
    private val head = atomic("")

    fun advance(to: Int): Boolean = head.moveForward("x".repeat(to), limit)

    fun position(): Int = head.value.length
}

internal inline fun <T : CharSequence> AtomicRef<T>.moveForward(to: T, limit: Int): Boolean = loop { current ->
    if (to.length > limit) return false
    if (to.length <= current.length) return true
    if (compareAndSet(current, to)) return true
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Cursor

fun box(): String {
    val cursor = Cursor(5)
    if (!cursor.advance(2)) return "fail: advance 2"
    if (cursor.position() != 2) return "fail: position 2"
    if (!cursor.advance(1)) return "fail: advance behind"
    if (cursor.position() != 2) return "fail: position behind"
    if (cursor.advance(9)) return "fail: advance past the limit"
    if (cursor.position() != 2) return "fail: position past the limit"
    return "OK"
}
