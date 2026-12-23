// FILE: Lib.kt

package lib

class Counter {
    companion object {
        var count: Int = 41
    }
}
// FILE: Use.kt

import lib.Counter

fun read(): Int = Counter.count + 1

fun box(): String = if (read() == 42) "OK" else "F"
