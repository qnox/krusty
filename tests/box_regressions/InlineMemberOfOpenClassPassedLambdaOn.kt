// MODULE: lib
// An inline member of an open class is final: a call expands its body and dispatches through no
// slot. A private inline function that passes its own lambda parameter on inside a lambda it hands
// to such a member, as kotlinx.coroutines' `notifyHandlers` does with `NodeList.forEach`, invokes
// that parameter wherever the nested lambda is expanded.
open class Node

class Item(val value: Int) : Node()

open class Head : Node() {
    var first: Node? = null
    var second: Node? = null

    inline fun forEach(block: (Node) -> Unit) {
        block(first!!)
        block(second!!)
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

fun registryOf(first: Int, second: Int): Registry {
    val registry = Registry()
    registry.first = Item(first)
    registry.second = Item(second)
    return registry
}

// MODULE: main(lib)
fun box(): String {
    val sink = mutableListOf<Int>()
    registryOf(1, 3).notifyAbove(2, sink)
    registryOf(4, 2).notifyAbove(2, sink)
    return if (sink == listOf(3, 4)) "OK" else "got $sink"
}
