// A library declares type aliases and uses them in its classes' and functions' signatures and
// bodies. A program linked against the library's KLIB calls those bodies through the aliases.
// MODULE: lib
// FILE: Library.kt
package fixture

typealias Count = Int

typealias Name = String

class Tally(val label: Name, var count: Count) {
    fun add(more: Count): Count {
        count = count + more
        return count
    }
}

typealias Counter = Tally

fun startAt(start: Count): Counter = Tally("start", start)

fun describe(tally: Counter): Name {
    val shown: Name = tally.label
    return "$shown ${tally.count}"
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val tally: Counter = startAt(40)
    if (tally.add(2) != 42) return "add: ${tally.count}"
    val count: Count = tally.count
    if (count != 42) return "count: $count"
    if (describe(tally) != "start 42") return "describe: ${describe(tally)}"
    return "OK"
}
