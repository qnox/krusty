// WITH_STDLIB
// WITH_ATOMICFU
// A dependency's class private to its file holds an atomic array of nullable elements, as
// kotlinx.coroutines' `SemaphoreSegment` does: the plugin types that field with a type parameter of
// the atomic array's own declaration, which the class's members read as its erasure.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomicArrayOfNulls

private class Segment(capacity: Int) {
    private val cells = atomicArrayOfNulls<String>(capacity)

    fun put(index: Int, value: String) {
        cells[index].value = value
    }

    fun read(index: Int): String? = cells[index].value
}

fun describe(): String {
    val segment = Segment(3)
    segment.put(1, "b")
    return "${segment.read(0)}/${segment.read(1)}/${segment.read(2)}"
}

// MODULE: main(lib)
// FILE: main.kt
import lib.describe

fun box(): String {
    val described = describe()
    return if (described == "null/b/null") "OK" else "fail: $described"
}
