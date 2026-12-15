// MODULE: lib
// FILE: Producer.kt
package fixture.secondaryonly

private open class Base(private val seed: Int) {
    fun seedValue(): Int = seed
}

private class Queue : Base {
    private var total = 1

    constructor(count: Int) : super(count * 2) {
        total += count
    }

    constructor() : this(3) {
        total *= 5
    }

    constructor(first: Int, second: Int) : this(first + second)

    fun totalValue(): Int = total
}

private class Pair<T> {
    private val value: T
    private var mark: Int = 1

    constructor(value: T) {
        this.value = value
        mark += 1
    }

    constructor(value: T, enabled: Boolean) : this(value) {
        if (enabled) mark *= 7
    }

    fun describe(): String = value.toString() + mark
}

private class Counter {
    private var count = 10

    constructor(step: Int) {
        count += step
    }

    constructor(step: String) {
        count += 6
    }

    constructor() : this(1)

    fun countValue(): Int = count
}

fun counter(): Int = Counter().countValue() * 100 + Counter("abc").countValue()

fun queue(): Int = Queue().totalValue() * 100 + Queue().seedValue()

fun queueOf(first: Int, second: Int): Int = Queue(first, second).totalValue()

fun pair(value: String): String = Pair(value, true).describe()

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.secondaryonly

fun box(): String {
    if (queue() != 2006) return "no-primary chain through the superclass constructor"
    if (queueOf(2, 3) != 6) return "no-primary direct chain"
    if (pair("p") != "p14") return "no-primary generic class without a superclass"
    if (counter() != 1116) return "several constructors delegating to the superclass"
    return "OK"
}
