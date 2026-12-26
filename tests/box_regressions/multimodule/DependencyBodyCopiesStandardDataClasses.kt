// MODULE: lib
// FILE: Library.kt
package fixtures

fun bump(pair: Pair<Int, Int>): Pair<Int, Int> = pair.copy(first = pair.first + 1)

fun relabel(value: IndexedValue<String>): IndexedValue<String> = value.copy(value = value.value + "!")

fun reorder(triple: Triple<Int, Int, Int>): Triple<Int, Int, Int> =
    triple.copy(second = triple.third, third = triple.second)

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    if (bump(1 to 2) != (2 to 2)) return "Fail pair ${bump(1 to 2)}"
    if (relabel(IndexedValue(3, "x")) != IndexedValue(3, "x!")) return "Fail indexed ${relabel(IndexedValue(3, "x"))}"
    if (reorder(Triple(1, 2, 3)) != Triple(1, 3, 2)) return "Fail triple ${reorder(Triple(1, 2, 3))}"
    return "OK"
}
