// MODULE: library
// FILE: Library.kt
package fixture

class Ticker(val name: String)

fun countdown(start: Int, label: String): String {
    val separator = ","
    var calls = 0
    fun Ticker.render(value: Int, tail: String): String {
        calls += 1
        if (value <= 0) return name + tail
        val next = { render(value - 1, tail) }
        return value.toString() + separator + next()
    }
    fun twice(text: String): String = text + separator + text
    val first = Ticker(label).render(start, "!")
    return twice(first) + ":" + calls
}

fun described(values: List<Int>): String {
    val prefix = "#"
    fun item(value: Int): String = prefix + value
    class Line(private val first: Int) {
        fun render(): String = item(first) + item(first + 1)
    }
    var text = ""
    for (value in values) text += Line(value).render()
    return text
}

fun remaining(limit: Int): String {
    class Budget(var left: Int) {
        fun spent(): Boolean = left <= 0
    }
    fun Budget.drain(step: Int): String {
        if (spent()) return "."
        left -= step
        val rest = { drain(step) }
        return left.toString() + rest()
    }
    val budget = Budget(limit)
    return budget.drain(2) + budget.spent()
}

fun exported(x: String): String {
    fun outer(): String {
        fun inner(): String = x
        return inner()
    }
    return outer()
}

fun suffixed(value: String): String = value + "?"

object Registry {
    val tag = "registered"
}

fun unused(label: String): String {
    fun neverCalled(): String = Registry.tag + suffixed(label)
    return label
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val counted = countdown(2, "go")
    if (counted != "2,1,go!,2,1,go!:3") return "countdown $counted"
    val lines = described(listOf(1, 5))
    if (lines != "#1#2#5#6") return "described $lines"
    val drained = remaining(5)
    if (drained != "31-1.true") return "remaining $drained"
    val nested = exported("x")
    if (nested != "x") return "exported $nested"
    val kept = unused("u")
    return if (kept == "u") "OK" else "unused $kept"
}
