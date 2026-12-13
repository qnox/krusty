// An inline function that invokes its lambda parameter inside a lambda it hands to another inline
// member keeps the `for` loop's iterator calls on the lines kotlinc gives them: the calls realized
// through the platform iterator are copies of the inner body, under the frames they were copied
// through.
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

fun box(): String {
    val registry = Registry()
    for (value in listOf(1, 3, 2, 4)) registry.nodes.add(Item(value))
    val sink = mutableListOf<Int>()
    registry.notifyAbove(2, sink)
    return if (sink == listOf(3, 4)) "OK" else "got $sink"
}
