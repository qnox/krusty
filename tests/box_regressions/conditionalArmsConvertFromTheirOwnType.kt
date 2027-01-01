interface Node

sealed interface Ref : Node {
    class Leaf(val name: String) : Ref
    class Wrapped(val inner: Leaf, val args: List<Node>) : Ref
}

fun leaf(name: String): Ref.Leaf = Ref.Leaf(name)

fun plainReturn(wrap: Any): Node {
    return if (wrap is String) Ref.Wrapped(leaf("w"), listOf(leaf(wrap))) else leaf("l")
}

fun returnInLet(wrap: Any?): Node {
    wrap?.let {
        return if (it is String) Ref.Wrapped(leaf("w"), listOf(leaf(it))) else leaf("l")
    }
    return leaf("none")
}

fun returnInWhen(kind: Int): Node {
    return when (kind) {
        0 -> Ref.Wrapped(leaf("w"), emptyList())
        1 -> leaf("l")
        else -> Ref.Wrapped(leaf("x"), emptyList())
    }
}

fun describe(node: Node): String = when (node) {
    is Ref.Wrapped -> "wrapped:${node.inner.name}:${node.args.size}"
    is Ref.Leaf -> "leaf:${node.name}"
    else -> "other"
}

fun box(): String {
    val results = listOf(
        describe(plainReturn("a")),
        describe(plainReturn(1)),
        describe(returnInLet("a")),
        describe(returnInLet(1)),
        describe(returnInLet(null)),
        describe(returnInWhen(0)),
        describe(returnInWhen(1)),
        describe(returnInWhen(2)),
    )
    val expected = listOf(
        "wrapped:w:1", "leaf:l", "wrapped:w:1", "leaf:l", "leaf:none",
        "wrapped:w:0", "leaf:l", "wrapped:x:0",
    )
    return if (results == expected) "OK" else results.toString()
}
