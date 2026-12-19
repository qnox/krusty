// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package library

private fun received(value: Any): String = value.toString()

fun <P> guarded(value: P?): String {
    if (value == null) return "absent"
    return received(value)
}

fun <P> asserted(value: P?): String = received(value!!)

// MODULE: main(library)
// FILE: Main.kt
import library.asserted
import library.guarded

fun box(): String {
    if (guarded<Int>(null) != "absent") return "null guard"
    if (guarded(17) != "17") return "guarded operand"
    if (asserted(23) != "23") return "asserted operand"
    try {
        asserted<Int>(null)
        return "missing assertion"
    } catch (_: NullPointerException) {
        return "OK"
    }
}
