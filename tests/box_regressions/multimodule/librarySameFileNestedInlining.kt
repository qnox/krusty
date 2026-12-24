// WITH_STDLIB
// MODULE: lib
// FILE: InlineCalls.kt
@file:Suppress("NOTHING_TO_INLINE")
package fixtures

private inline fun pick(value: Int): Int {
    if (value == 0) return 7
    return value + 1
}

fun calculate(value: Int): Int = pick(pick(value))

// MODULE: main(lib)
// FILE: main.kt
import fixtures.calculate

fun box(): String = if (calculate(0) == 8 && calculate(9) == 11) "OK" else "wrong value"
