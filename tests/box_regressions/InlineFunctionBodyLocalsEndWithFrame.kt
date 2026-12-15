// A same-file inline function that calls another inline function with a lambda over its own
// function parameter expands the callee's body into its own. The callee's body locals (a plain
// `val`, and a loop's `current`) end with the callee's frame, after the `nop` that stands for its
// return, exactly where kotlinc ends them.
class Node(val value: Int) {
    var next: Node? = null
}

inline fun Node.visit(block: (Node) -> Unit) {
    val following = next
    block(this)
    if (following != null) println(following.value)
}

inline fun Node.forEachNext(block: (Node) -> Unit) {
    var current = next
    while (current != null) {
        block(current)
        current = current.next
    }
}

inline fun Node.visitTwice(block: (Node) -> Unit) {
    visit { node -> block(node) }
}

inline fun Node.forEachTwice(block: (Node) -> Unit) {
    forEachNext { node -> block(node) }
}

fun box(): String {
    val head = Node(1)
    head.next = Node(2)
    head.next!!.next = Node(3)
    var sum = 0
    head.visitTwice { sum += it.value }
    head.forEachTwice { sum += it.value }
    return if (sum == 6) "OK" else "sum=$sum"
}
