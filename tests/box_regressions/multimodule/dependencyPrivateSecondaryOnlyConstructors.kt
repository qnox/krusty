// MODULE: lib
// FILE: Producer.kt
package fixture.secondaryonly

private open class Base(val seed: Int)

private class Queue : Base {
    var total = 1

    constructor(count: Int) : super(count * 2) {
        total += count
    }

    constructor() : this(3) {
        total *= 5
    }

    constructor(first: Int, second: Int) : this(first + second)
}

private class Pair<T> {
    val value: T
    var mark: Int = 1

    constructor(value: T) {
        this.value = value
        mark += 1
    }

    constructor(value: T, enabled: Boolean) : this(value) {
        if (enabled) mark *= 7
    }
}

fun queue(): Int = Queue().total * 100 + Queue().seed

fun queueOf(first: Int, second: Int): Int = Queue(first, second).total

fun pair(value: String): String {
    val pair = Pair(value, true)
    return pair.value + pair.mark
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.secondaryonly

fun box(): String {
    if (queue() != 2006) return "no-primary chain through the superclass constructor"
    if (queueOf(2, 3) != 6) return "no-primary direct chain"
    if (pair("p") != "p14") return "no-primary generic class without a superclass"
    return "OK"
}
