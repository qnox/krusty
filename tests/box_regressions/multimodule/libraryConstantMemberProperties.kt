// A library class whose properties are initialized by constants, read by a program linked against its
// KLIB.
// MODULE: lib
// FILE: Limits.kt
package fixture

class Limits(val name: String) {
    val size: Int = 2
    val label: String = "limit"
    var open: Boolean = true
    private val hidden: Long = 7L
    fun hiddenValue(): Long = hidden
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val limits = Limits("x")
    if (limits.size != 2) return "size"
    if (limits.label != "limit") return "label"
    if (!limits.open) return "open"
    limits.open = false
    if (limits.open) return "closed"
    if (limits.hiddenValue() != 7L) return "hidden"
    return "OK"
}
