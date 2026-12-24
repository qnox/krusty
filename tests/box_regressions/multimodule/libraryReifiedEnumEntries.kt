// WITH_STDLIB
// A library's inline function reads the entries of an enum through `enumEntries` of its reified
// type parameter; the program names the enum the library declares and one it declares itself.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlin.enums.enumEntries

enum class Mode { FAST, SLOW }

inline fun <reified T : Enum<T>> entryNames(): String = enumEntries<T>().joinToString("/") { it.name }

// MODULE: main(lib)
// FILE: Main.kt
import lib.Mode
import lib.entryNames

enum class Local { A, B, C }

fun box(): String {
    if (entryNames<Mode>() != "FAST/SLOW") return "Fail Mode: ${entryNames<Mode>()}"
    if (entryNames<Local>() != "A/B/C") return "Fail Local: ${entryNames<Local>()}"
    return "OK"
}
