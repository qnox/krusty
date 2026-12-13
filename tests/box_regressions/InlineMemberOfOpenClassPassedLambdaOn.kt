// MODULE: lib
// An inline member of an open class is final: a call expands its body and dispatches through no
// slot. A private inline function that passes its own lambda parameter on inside a lambda it hands
// to such a member, as kotlinx.coroutines' `notifyHandlers` does with `NodeList.forEach`, invokes
// that parameter wherever the nested lambda is expanded.
open class Node

class Item(val value: Int) : Node()

open class Head : Node() {
    val nodes = ArrayList<Node>()

    inline fun forEach(block: (Node) -> Unit) {
        for (node in nodes) block(node)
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
    for (value in values) registry.nodes.add(Item(value))
    return registry
}

// MODULE: main(lib)
fun box(): String {
    val sink = mutableListOf<Int>()
    registryOf(1, 3, 2, 4).notifyAbove(2, sink)
    return if (sink == listOf(3, 4)) "OK" else "got $sink"
}
