// A library's top-level properties hold the values their initializers compute, its functions read
// and write them, and a program linked against the library's KLIB reads and writes them through
// their accessors.
// MODULE: lib
// FILE: Library.kt
package fixture

val greeting = "hello"

var counter = 40

internal val base = 2

val doubled = twice(21)

var label: String? = null

fun twice(value: Int): Int = value * base

fun bump(): Int {
    counter = counter + 1
    return counter
}

fun describe(): String = "$greeting $counter ${label ?: "none"}"

class Box(val value: Int) {
    fun scaled(): Int = value * base
}

val box = Box(3)

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (greeting != "hello") return "greeting: $greeting"
    if (doubled != 42) return "doubled: $doubled"
    if (bump() != 41) return "bump: $counter"
    counter = 7
    if (bump() != 8) return "bump after write: $counter"
    if (describe() != "hello 8 none") return "describe: ${describe()}"
    label = "set"
    if (describe() != "hello 8 set") return "describe with label: ${describe()}"
    if (box.scaled() != 6) return "box: ${box.scaled()}"
    return "OK"
}
