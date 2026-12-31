// WITH_STDLIB
// Entering a function of a file initializes that file. A file with no property has nothing to
// initialize, so its functions ask nothing on entry, and a file they call into still runs its
// own initializers once, at the first function or property of it that is reached.
// FILE: counted.kt
val events = StringBuilder()
val seed = run {
    events.append("counted;")
    7
}

fun bump(): Int {
    events.append("bump;")
    return seed + 1
}

// FILE: plain.kt
fun twice(value: Int): Int = value * 2

fun through(): Int = twice(bump())

class Plain {
    fun answer(): Int = twice(21)
}

// FILE: main.kt
fun box(): String {
    if (twice(2) != 4) return "twice"
    if (Plain().answer() != 42) return "member"
    val reference: (Int) -> Int = ::twice
    if (reference(5) != 10) return "reference"
    if (through() != 16) return "through"
    if (events.toString() != "counted;bump;") return "events: $events"
    if (through() != 16) return "through again"
    if (events.toString() != "counted;bump;bump;") return "events again: $events"
    return "OK"
}
