open class Node

class Items(private val items: List<Node>) : Node(), List<Node> by items

fun asListIf(node: Node?): List<Node> {
    return if (node is Items) node else emptyList()
}

fun asListWhen(node: Node?): List<Node> =
    when (node) {
        is Items -> node
        else -> emptyList()
    }

fun asCollectionReturn(node: Node?): Collection<Node> {
    if (node is Items) return node
    return emptyList()
}

fun asListLocal(node: Node?): Int {
    if (node is Items) {
        val items: List<Node> = node
        return items.size
    }
    return -1
}

fun box(): String {
    val items = Items(listOf(Node(), Node()))
    if (asListIf(items).size != 2) return "Fail if"
    if (asListIf(Node()).isNotEmpty()) return "Fail if else"
    if (asListWhen(items).size != 2) return "Fail when"
    if (asCollectionReturn(items).size != 2) return "Fail return"
    if (asCollectionReturn(null).isNotEmpty()) return "Fail return else"
    if (asListLocal(items) != 2) return "Fail local"
    if (asListLocal(null) != -1) return "Fail local else"
    return "OK"
}
