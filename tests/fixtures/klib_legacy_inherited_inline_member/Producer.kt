package fixture.inheritedinline

open class Head(val seed: Int) {
    inline fun visit(action: (Int) -> Unit) {
        action(seed)
        action(seed + 1)
    }
}

class Nodes(seed: Int) : Head(seed)

private inline fun notify(nodes: Nodes, predicate: (Int) -> Boolean): Int {
    var total = 0
    nodes.visit { value ->
        if (predicate(value)) total += value
    }
    return total
}

fun select(seed: Int, threshold: Int): Int = notify(Nodes(seed)) { it > threshold }

fun early(seed: Int): Int = notify(Nodes(seed)) { value ->
    if (value > seed) return value + 100
    false
}
