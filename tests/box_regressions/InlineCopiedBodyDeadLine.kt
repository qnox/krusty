// An inline function whose body expands another inline call with a non-local `return` lambda,
// copied into a caller: the dead line left behind by the `return` stands where the copied body
// ended, not ahead of its first instruction.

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
        if (next == null) {
            if (current.markAsClosed()) return current
        } else {
            current = next
        }
    }
}

fun <N : Node<N>> closeNode(node: N): N = node.close()

fun box(): String {
    val last = closeNode(Segment(Segment(null)))
    if (last.following != null) return "FAIL: not the last segment"
    return "OK"
}
