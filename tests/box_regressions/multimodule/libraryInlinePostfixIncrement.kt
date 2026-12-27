// MODULE: lib
// FILE: Counting.kt
package probes

inline fun forever(action: (Int) -> Unit): Nothing {
    var round = 0
    while (true) action(round++)
}

inline fun countedDown(action: (Int) -> Unit): Int {
    var left = 3
    while (left > 0) action(left--)
    return left
}

// MODULE: main(lib)
// FILE: box.kt
import probes.countedDown
import probes.forever

fun box(): String {
    val seen = StringBuilder()
    if (countedDown { seen.append(it) } != 0) return "result"
    if (seen.toString() != "321") return "rounds: $seen"
    var stopped = -1
    run {
        forever { round ->
            if (round == 2) {
                stopped = round
                return@run
            }
        }
    }
    return if (stopped == 2) "OK" else "stopped at $stopped"
}
