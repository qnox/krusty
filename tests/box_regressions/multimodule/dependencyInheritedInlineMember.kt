// WITH_STDLIB
// MODULE: lib
// FILE: Producer.kt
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

// MODULE: main(lib)
// FILE: Main.kt
import fixture.inheritedinline.early
import fixture.inheritedinline.select

fun box(): String {
    check(select(5, 5) == 6)
    check(select(10, 0) == 21)
    check(select(2, 5) == 0)
    check(early(8) == 109)
    return "OK"
}
