// MODULE: lib
// FILE: Producer.kt
package fixture.localconstructors

import kotlin.jvm.JvmInline

private class Cell(var number: Int)

@JvmInline
private value class Reading private constructor(private val cell: Cell) {
    constructor(start: Int) : this(Cell(start)) {
        cell.number += 10
    }

    constructor() : this(2) {
        cell.number *= 3
    }

    fun number(): Int = cell.number
}

private class Entry<T> private constructor(val value: T, var mark: Int) {
    constructor(value: T) : this(value, 3) {
        mark += 1
    }

    constructor(value: T, enabled: Boolean) : this(value) {
        if (enabled) mark *= 2
    }
}

fun reading(): Int = Reading().number()

fun reading(start: Int): Int = Reading(start).number()

fun mark(value: String): String {
    val entry = Entry(value, true)
    return entry.value + entry.mark
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.localconstructors

fun box(): String {
    if (reading() != 36) return "chained private value constructor"
    if (reading(7) != 17) return "direct private value constructor"
    if (mark("entry") != "entry8") return "chained private generic constructor"
    return "OK"
}
