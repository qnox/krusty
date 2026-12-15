// WITH_STDLIB
// WITH_ATOMICFU
// A dependency maps the elements of a generic class's atomic array to the class's own type
// parameter, nullable, as kotlinx.coroutines' `OnDemandAllocatingPool.stateRepresentation` does:
// each element read is the `Any?` the array's accessor returns, and the lambda's result is `T?`.
// MODULE: lib
// FILE: Pool.kt
package lib

import kotlinx.atomicfu.atomicArrayOfNulls

class Pool<T>(private val capacity: Int) {
    private val elements = atomicArrayOfNulls<T>(capacity)

    fun put(index: Int, element: T) {
        elements[index].value = element
    }

    fun snapshot(): List<T?> = (0 until capacity).map { elements[it].value }

    fun describe(): String = snapshot().toString()
}

// A parameter with a non-null bound erases to that bound, and `T?` to the bound made nullable.
class Bounded<T : Any>(private val capacity: Int) {
    private val elements = atomicArrayOfNulls<T>(capacity)

    fun put(index: Int, element: T) {
        elements[index].value = element
    }

    fun snapshot(): List<T?> = (0 until capacity).map { elements[it].value }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Bounded
import lib.Pool

fun box(): String {
    val pool = Pool<String>(3)
    pool.put(1, "b")
    if (pool.snapshot() != listOf(null, "b", null)) return "fail: snapshot ${pool.snapshot()}"
    if (pool.describe() != "[null, b, null]") return "fail: describe ${pool.describe()}"
    val bounded = Bounded<String>(2)
    bounded.put(0, "a")
    if (bounded.snapshot() != listOf("a", null)) return "fail: bounded ${bounded.snapshot()}"
    return "OK"
}
