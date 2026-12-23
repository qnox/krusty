// FILE: Lib.kt

package lib

class Limits {
    companion object {
        const val MAX: Int = 42
    }
}
// FILE: Use.kt

import lib.Limits

fun limit(): Int = Limits.MAX

fun box(): String = if (limit() == 42) "OK" else "F"
