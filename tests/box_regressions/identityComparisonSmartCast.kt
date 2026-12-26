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

fun box(): String {
    val node = Node("a")
    val result = Node("x").pick(Node("OK")).name + node.pick(node).name + node.same(node) + node.same(1)
    return if (result == "OKaa-") "OK" else result
}
