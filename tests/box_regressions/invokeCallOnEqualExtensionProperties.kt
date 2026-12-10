class Node(val id: String)
class Other(val name: String)
class Edge<S>(val value: S)

val <T : Number> T.edge: Edge<Node> get() = Edge(Node("number"))
val <T : Comparable<T>> T.edge: Edge<Other> get() = Edge(Other("comparable"))

operator fun <S> Edge<S>.invoke(action: (S) -> String): String = action(value)

operator fun <S> Edge<S>.invoke(times: Int): String = "x" + times

fun box(): String {
    val bare = with(7) { edge { it.id } }
    val qualified = 7.edge { it.id }
    val plain = with(7) { edge(2) }
    return if (bare == "number" && qualified == "number" && plain == "x2") "OK" else "bare=$bare qualified=$qualified plain=$plain"
}
