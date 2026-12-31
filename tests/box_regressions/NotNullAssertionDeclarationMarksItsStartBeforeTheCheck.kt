// WITH_STDLIB

class Node(val id: String, val next: Node?)

fun consume(node: Node) {}

fun chained(nodes: List<Node>): Node {
    val x = nodes
        .first { it.id == "a" }
        .next!!
    return x
}

fun valueOnTheNextLine(node: Node) {
    val x =
        node
            .next!!
    consume(x)
}

fun twoChecks(node: Node) {
    val x = node
        .next!!
        .next!!
    consume(x)
}

fun notADeclaration(node: Node): Node =
    node
        .next!!
        .next!!

fun box(): String {
    val tail = Node("c", null)
    val middle = Node("b", tail)
    val head = Node("a", middle)
    if (chained(listOf(head)) !== middle) return "chained"
    valueOnTheNextLine(head)
    twoChecks(head)
    if (notADeclaration(head) !== tail) return "plain"
    return "OK"
}
