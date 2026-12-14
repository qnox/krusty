// A reified inline function from another module is expanded from its serialized body, so the body
// has to carry the type arguments of the generic functions and members of its own module that it calls.
// MODULE: lib
// FILE: Lib.kt
package lib

fun <R> keep(value: R): R = value

class Box {
    fun <R> wrap(value: R): List<R> = listOf(value)
}

inline fun <reified T> checked(value: Any): T = keep(value as T)

inline fun <reified T> boxed(value: Any): List<T> = Box().wrap(value as T)

// MODULE: main(lib)
// FILE: Main.kt
import lib.*

fun box(): String {
    if (checked<String>("O") + boxed<String>("K").single() != "OK") return "fail value"
    try {
        checked<String>(1)
        return "fail cast"
    } catch (e: ClassCastException) {
    }
    return "OK"
}
