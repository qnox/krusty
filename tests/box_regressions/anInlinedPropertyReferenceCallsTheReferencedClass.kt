// WITH_STDLIB
interface Named {
    val name: String
}

open class Base {
    val id: Int = 7
    var count: Int = 1
}

abstract class Node : Base(), Named

class Leaf : Node() {
    override val name = "leaf"
}

fun names(nodes: List<Node>) = nodes.map(Node::name)

fun ids(nodes: List<Node>) = nodes.map(Node::id)

fun counts(nodes: List<Node>) = nodes.map(Node::count)

fun bound(node: Node) = listOf(0).map { node }.map(Node::name).first() + run(node::name)

fun box(): String {
    val nodes = listOf<Node>(Leaf())
    val result = "${names(nodes)} ${ids(nodes)} ${counts(nodes)} ${bound(Leaf())}"
    return if (result == "[leaf] [7] [1] leafleaf") "OK" else result
}
