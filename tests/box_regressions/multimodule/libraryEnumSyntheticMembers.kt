// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

enum class Level(val weight: Int) {
    LOW(1),
    MID(5),
    HIGH(9)
}

fun count(): Int = Level.values().size

fun last(): Level = Level.values()[2]

fun parse(name: String): Level = Level.valueOf(name)

fun entryCount(): Int = Level.entries.size

fun middle(): Level = Level.entries[1]

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (count() != 3) return "count"
    if (last().weight != 9) return "last"
    if (parse("MID").weight != 5) return "parse"
    if (entryCount() != 3) return "entryCount"
    if (middle() !== Level.MID) return "middle"
    if (Level.values().size != 3) return "values"
    if (Level.valueOf("HIGH") !== Level.HIGH) return "valueOf"
    if (Level.entries.size != 3) return "entries"
    return "OK"
}
