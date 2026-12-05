interface Graph { val size: Int }
class Handle(override val size: Int) : Graph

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
    return "OK"
}
