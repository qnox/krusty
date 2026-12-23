// FILE: Lib.kt

package lib

open class Result {
    companion object {
        val NAME: String = "r"
    }
}
// FILE: Use.kt

import lib.Result

fun name(): String = Result.NAME

fun box(): String = if (name() == "r") "OK" else "F"
