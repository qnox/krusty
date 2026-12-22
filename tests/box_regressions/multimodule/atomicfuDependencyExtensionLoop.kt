// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's atomic extension function whose expression body is atomicfu's `loop`, which
// leaves only through the returns of its lambda, called on a field from another module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.atomic
import kotlinx.atomicfu.loop

private inline fun AtomicInt.moveForward(to: Int): Boolean = loop { current ->
    if (current >= to) return false
    if (compareAndSet(current, to)) return true
}

class Cursor {
    private val position = atomic(0)

    fun moveForward(to: Int): Boolean = position.moveForward(to)
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Cursor

fun box(): String {
    val cursor = Cursor()
    if (!cursor.moveForward(3)) return "fail: first"
    if (cursor.moveForward(2)) return "fail: backwards"
    if (cursor.moveForward(3)) return "fail: same"
    if (!cursor.moveForward(4)) return "fail: second"
    return "OK"
}
