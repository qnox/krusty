// FILE: Declaration.kt
package lib

private fun twice(x: Int) = x * 2

internal inline fun <T> same(value: T): T = value

internal inline fun doubled(x: Int, f: (Int) -> Int): Int = f(twice(x))

class Counter private constructor(val start: Int) {
    private fun next() = start + 1

    internal inline fun nextVia(f: (Int) -> String): String = f(next())

    companion object {
        internal inline fun create(start: Int) = Counter(start)
    }
}

// FILE: Caller.kt
package lib

fun box(): String {
    if (same(7) != 7) return "same int"
    if (same("s") != "s") return "same string"
    if (doubled(3) { it + 1 } != 7) return "doubled"
    return Counter.create(1).nextVia { if (it == 2) "OK" else "next $it" }
}
