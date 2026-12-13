// MODULE: lib
// An inline member of an open class is final: a call expands its body and dispatches through no
// slot. A private inline function that passes its own lambda parameter on inside a lambda it hands
// to such a member, as kotlinx.coroutines' `notifyHandlers` does with `NodeList.forEach`, invokes
// that parameter wherever the nested lambda is expanded.
open class Node {
    var next: Node? = null
}

class Item(val value: Int) : Node()

open class Head : Node() {
    inline fun forEach(block: (Node) -> Unit) {
        var current = next
        while (current != null) {
            block(current)
            current = current.next
        }
    }
}

class Registry : Head() {
    fun notifyAbove(limit: Int, sink: MutableList<Int>) {
        notifyEach(sink) { it.value > limit }
    }

    private inline fun notifyEach(sink: MutableList<Int>, predicate: (Item) -> Boolean) {
        forEach { node ->
            if (node is Item && predicate(node)) sink.add(node.value)
        }
    }
}

fun registryOf(vararg values: Int): Registry {
    val registry = Registry()
    var tail: Node = registry
    for (value in values) {
        val item = Item(value)
        tail.next = item
        tail = item
    }
    return registry
}

// MODULE: main(lib)
fun box(): String {
    val sink = mutableListOf<Int>()
    registryOf(1, 2, 3, 4).notifyAbove(2, sink)
    return if (sink == listOf(3, 4)) "OK" else "got $sink"
}
