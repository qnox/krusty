// WITH_ATOMICFU
import kotlinx.atomicfu.AtomicRef
import kotlinx.atomicfu.atomic

class Node(val id: Long)

class Chain {
    private val head = atomic(Node(0))

    fun advance(id: Long): Long = head.findAndMoveForward(
        id,
        Node(1),
        ::grow,
    ).id

    private fun grow(id: Long, from: Node): Node = Node(id + from.id)

    fun headId(): Long = head.value.id
}

private inline fun AtomicRef<Node>.findAndMoveForward(
    id: Long,
    startFrom: Node,
    noinline create: (Long, Node) -> Node,
): Node {
    while (true) {
        val node = if (startFrom.id >= id) startFrom else create(id, startFrom)
        if (moveForward(node)) return node
    }
}

private inline fun AtomicRef<Node>.moveForward(to: Node): Boolean {
    while (true) {
        val current = value
        if (current.id >= to.id) return true
        if (compareAndSet(current, to)) return true
    }
}

fun box(): String {
    val chain = Chain()
    if (chain.advance(1) != 1L) return "fail: first advance ${chain.advance(1)}"
    if (chain.advance(5) != 6L) return "fail: second advance"
    if (chain.headId() != 6L) return "fail: head ${chain.headId()}"
    return "OK"
}
