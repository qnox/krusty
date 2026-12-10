// MODULE: lib
// FILE: Lib.kt
package lib

fun <T : CharSequence> String.pick(vararg values: T): T = values[values.size - 1]
// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String {
    val spread = "".pick(*arrayOf("O", "K"))
    if (spread != "K") return "fail spread: $spread"
    val elements = "".pick("a", "OK")
    if (elements != "OK") return "fail elements: $elements"
    val single = "".pick("OK")
    if (single != "OK") return "fail single: $single"
    return "OK"
}
