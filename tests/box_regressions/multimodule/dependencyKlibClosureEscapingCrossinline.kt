// WITH_STDLIB
// MODULE: lib
// FILE: Producer.kt
package fixture.crossinlinecapture

private inline fun defer(crossinline action: () -> Int): () -> Int = { action() }

fun plusOne(start: Int): () -> Int = defer { start + 1 }

// MODULE: main(lib)
// FILE: Main.kt
import fixture.crossinlinecapture.plusOne

fun box(): String {
    val first = plusOne(10)
    val second = plusOne(20)
    check(second() == 21)
    check(first() == 11)
    check(first() == 11)
    return "OK"
}
