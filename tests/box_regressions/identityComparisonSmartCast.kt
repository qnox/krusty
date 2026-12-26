// `a === b` makes both operands one value, so where it holds each has the other's type.
class Node(val name: String) {
    fun pick(prev: Any): Node {
        val other = (if (prev === this) this else (prev as Node))
        if (other.name == "") return other
        return prev
    }

    fun same(value: Any?): String {
        if (value === this) return value.name
        if (value !== this) return "-"
        return value.name
    }
}

// One operand that can't be null is enough.
fun eitherSide(value: Any?, node: Node): Int = if (value === node) value.name.length else 0

fun nullableOther(value: Any, node: Node?): Int = if (value === node) value.name.length else 0

fun box(): String {
    val node = Node("a")
    val result = Node("x").pick(Node("OK")).name + node.pick(node).name + node.same(node) + node.same(1)
    val pair = Node("ab")
    val lengths = eitherSide(pair, pair) + nullableOther(node, node)
    return if (result == "OKaa-" && lengths == 3) "OK" else "$result $lengths"
}
