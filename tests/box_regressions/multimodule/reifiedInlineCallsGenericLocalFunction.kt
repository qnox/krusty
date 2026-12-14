// A reified inline function from another module is expanded from its serialized body, so the body
// has to carry the type arguments of the generic top-level functions of its own module that it calls.
// MODULE: lib
// FILE: Lib.kt
package lib

fun <R> keep(value: R): R = value

inline fun <reified T> checked(value: Any): T = keep(value as T)

// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String {
    if (checked<String>("OK") != "OK") return "fail value"
    try {
        checked<String>(1)
        return "fail cast"
    } catch (e: ClassCastException) {
    }
    return "OK"
}
