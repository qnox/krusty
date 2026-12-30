// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a file facade (`@file:JvmName`) is a JVM class; other targets have no equivalent.
// A file facade whose own name contains `__` is not a multifile part. A reference to its function
// names that facade as the reflection owner, never a prefix of its name.

// MODULE: lib
// FILE: Library.kt
@file:JvmName("Alpha__Beta")

package library

fun greet(name: String): String = "hi " + name

inline fun twice(value: Int): Int = value * 2

// MODULE: main(lib)
// FILE: main.kt
import library.greet
import library.twice

fun box(): String {
    val reference = ::greet
    if (reference("k") != "hi k") return "plain reference"
    val inlined: (Int) -> Int = ::twice
    if (inlined(4) != 8) return "inline reference"
    return "OK"
}
