// A library inline function narrows a `T?` local to `T` in the `else` of an `=== null` test, as
// kotlinc serializes the smart cast: the bare read, with no cast. The consumer expands the
// function from the library's serialized call.

// MODULE: lib
// FILE: Library.kt
package fixture

abstract class Node<N : Node<N>>(val following: N?) {
    var closed = false

    fun markAsClosed(): Boolean {
        if (closed) return false
        closed = true
        return true
    }
}

inline fun <N : Node<N>> Node<N>.nextOrIfClosed(onClosedAction: () -> Nothing): N? =
    if (closed && following == null) onClosedAction() else following

class Segment(next: Segment?) : Node<Segment>(next)

inline fun <N : Node<N>> N.close(): N {
    var current: N = this
    while (true) {
        val next = current.nextOrIfClosed { return current }
        if (next === null) {
            if (current.markAsClosed()) return current
        } else {
            current = next
        }
    }
}

fun <N : Node<N>> closeNode(node: N): N = node.close()

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val last = closeNode(Segment(Segment(null)))
    if (last.following != null) return "FAIL: not the last segment"
    return "OK"
}
