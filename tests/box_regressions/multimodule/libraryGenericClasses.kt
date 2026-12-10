// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

open class Crate<T>(val value: T) {
    fun echo(): T = value
}

class Pair2<A, B>(val first: A, val second: B)

class Named : Crate<String>("N")

fun named(): Named = Named()

fun ofInt(): Crate<Int> = Crate(41)

fun ofString(): Crate<String> = Crate("O")

fun nullable(): Crate<String?> = Crate(null)

fun pair(): Pair2<String, Int> = Pair2("K", 1)

fun <T> wrap(value: T): Crate<T> = Crate(value)

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    if (ofInt().echo() + 1 != 42) return "int"
    if (nullable().echo() != null) return "nullable"
    if (wrap(7L).echo() != 7L) return "generic-function"
    if (named().echo() != "N") return "subclass"
    return ofString().echo() + pair().first
}
