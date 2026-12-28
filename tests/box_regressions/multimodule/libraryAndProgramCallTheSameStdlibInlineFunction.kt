// A stdlib inline function that a library's body calls and the program calls itself. The library's
// serialized body keeps the call (as kotlinc's producer does without its inliner), so the program
// meets the function once as a library body's dependency and once as its own call; the program's
// own call is expanded in place whichever way the library names it.

// MODULE: lib
// FILE: Library.kt
package fixture

fun firstE(text: String): Int = text.indexOfFirst { it == 'e' }

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if ("1e5".indexOfFirst { it == 'E' || it == 'e' } != 1) return "the program's own call"
    if (firstE("12e") != 2) return "the library's call"
    return "OK"
}
