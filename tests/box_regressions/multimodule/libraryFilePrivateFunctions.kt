// MODULE: lib
// FILE: First.kt
package parts

private fun adjustment(value: Int): Int = value + 1

private inline fun apply(value: Int, transform: (Int) -> Int): Int = transform(value)

fun first(value: Int): Int = apply(value) { adjustment(it) }

// FILE: Second.kt
package parts

private fun adjustment(value: Int): Int = value + 2

fun second(value: Int): Int = adjustment(value)

// MODULE: main(lib)
// FILE: Main.kt
import parts.first
import parts.second

fun box(): String {
    if (first(10) != 11) return "first: ${first(10)}"
    if (second(10) != 12) return "second: ${second(10)}"
    return "OK"
}
