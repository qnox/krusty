// LANGUAGE: +MultiPlatformProjects
// An `actual` signature written through a `typealias` answers the `expect` one that names the type.

// MODULE: common
// FILE: common.kt
public expect open class Node() {
    public fun addLast(node: Node): Boolean
    public fun addAll(nodes: List<Node?>): Int
    public fun name(prefix: String?): String
}

public expect open class Head() : Node {
    public inline fun forEach(block: (Node) -> Unit)
}

public expect fun <V> keep(value: V): V

public expect class Holder<V>(value: V) {
    public fun replace(next: V): V
}

// FILE: use.kt
class NodeList : Head()

abstract class JobNode : Node()

fun box(): String {
    val list = NodeList()
    list.addLast(object : JobNode() {})
    var count = 0
    list.forEach { count++ }
    if (count != 1 || list.addAll(listOf(list, null)) != 2) return "no"
    if (keep(1) != 1 || Holder("a").replace("b") != "b") return "shadowed"
    return "O" + list.name(null)
}

// MODULE: concurrent()()(common)
// FILE: text.kt
package q

typealias Text = String

// FILE: concurrent.kt
// A declaration's own type parameter shadows an imported alias of the same spelling.
import q.Text as V

private typealias N = Node
private typealias Visit = (N) -> Unit
private typealias Many<T> = List<T>
private typealias Text = String?
private typealias Name = String
private typealias Label = Name

public actual open class Node {
    var next: N? = null
    public actual fun addLast(node: N): Boolean { next = node; return true }
    public actual fun addAll(nodes: Many<N?>): Int = nodes.size
    public actual fun name(prefix: Text): Label = prefix ?: "K"
}

public actual open class Head : Node() {
    public actual inline fun forEach(block: Visit) { next?.let(block) }
}

public actual fun <V> keep(value: V): V = value

public actual class Holder<V> actual constructor(value: V) {
    public actual fun replace(next: V): V = next
}
