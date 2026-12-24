interface Graph { val size: Int }
class Handle(override val size: Int) : Graph

interface ClosableGraph : Graph, AutoCloseable

class Resource(override val size: Int) : ClosableGraph {
    var closed = false
    override fun close() {
        closed = true
    }
}

fun box(): String {
    val handle = Handle(3)
    // The lambda writes a supertype of the receiver as its parameter type: the inlined parameter is
    // that declared type, not the receiver's.
    val viaLet = handle.let { graph: Graph -> graph.size }
    if (viaLet != 3) return "fail let: $viaLet"
    var seen = 0
    handle.also { graph: Graph -> seen = graph.size }
    if (seen != 3) return "fail also: $seen"
    val viaAny = handle.let { any: Any -> if (any is Graph) any.size else -1 }
    if (viaAny != 3) return "fail any: $viaAny"
    // A bounded type parameter (`T : AutoCloseable?`) is both the receiver and the lambda's
    // parameter: the lambda's supertype parameter bounds it from above and does not widen it.
    val resource = Resource(4)
    val viaUse = resource.use { graph: Graph -> graph.size }
    if (viaUse != 4) return "fail use: $viaUse"
    if (!resource.closed) return "fail use closed"
    val viaAutoCloseable = Resource(5).use { closeable: AutoCloseable -> closeable.hashCode() * 0 + 5 }
    if (viaAutoCloseable != 5) return "fail use closeable: $viaAutoCloseable"
    val viaOwnType = Resource(6).use { own: ClosableGraph -> own.size }
    if (viaOwnType != 6) return "fail use own: $viaOwnType"
    return "OK"
}
