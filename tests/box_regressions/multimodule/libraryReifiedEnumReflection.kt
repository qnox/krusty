// WITH_STDLIB
// A library's inline function reads an enum through `enumValueOf` and `enumValues` of its
// reified type parameter; the program names the enum the library declares and one it
// declares itself.
// MODULE: lib
// FILE: Library.kt
package lib

enum class Mode { FAST, SLOW }

inline fun <reified T : Enum<T>> parse(name: String): T = enumValueOf<T>(name)

inline fun <reified T : Enum<T>> names(): String = enumValues<T>().joinToString("/") { it.name }

// MODULE: main(lib)
// FILE: Main.kt
import lib.Mode
import lib.names
import lib.parse

enum class Local { A, B, C }

fun box(): String {
    if (parse<Mode>("SLOW") != Mode.SLOW) return "Fail parse Mode"
    if (parse<Local>("B") != Local.B) return "Fail parse Local"
    if (names<Mode>() != "FAST/SLOW") return "Fail names Mode: ${names<Mode>()}"
    if (names<Local>() != "A/B/C") return "Fail names Local: ${names<Local>()}"
    return "OK"
}
