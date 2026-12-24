// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

annotation class Marker(val name: String)

annotation class Flag

class Holder(val value: Int) {
    fun twice(): Int = value * 2
}

fun hold(): Holder = Holder(21)

fun twice(holder: Holder): Int = holder.twice()

// MODULE: main(lib)
// FILE: main.kt
import lib.*

@Marker("x")
@Flag
class Used

fun box(): String {
    if (twice(hold()) != 42) return "holder"
    return "OK"
}
