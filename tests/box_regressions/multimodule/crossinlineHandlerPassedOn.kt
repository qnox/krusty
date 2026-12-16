// WITH_STDLIB
// A dependency's inline function hands its crossinline lambda on, through a generic inline loop
// whose type argument it binds, to a lambda that reads it and returns from the function; another
// inline function then passes its own crossinline parameter on to that one, from another module.
// MODULE: lib
// FILE: Library.kt
package lib

inline fun <S> spin(handler: () -> S, action: (S) -> Unit) {
    while (true) action(handler())
}

inline fun advance(crossinline handler: () -> Int, limit: Int): Boolean {
    spin(handler) { current ->
        if (current >= limit) return true
        if (handler() < 0) return false
    }
    return false
}

inline fun find(crossinline handler: () -> Int, limit: Int): Int {
    while (true) {
        if (advance(handler, limit)) return limit
    }
}

var reads = 0

fun scanAdvance(limit: Int): Boolean = advance({ reads += 1; reads * 10 }, limit)

fun scanFind(limit: Int): Int = find({ reads += 1; reads * 10 }, limit)

// MODULE: main(lib)
// FILE: main.kt
package fixture

import lib.reads
import lib.scanAdvance
import lib.scanFind

fun box(): String {
    if (!scanAdvance(25)) return "fail: advance"
    if (reads != 3) return "fail: advance reads $reads"
    reads = 0
    if (scanFind(25) != 25) return "fail: find"
    if (reads != 3) return "fail: find reads $reads"
    return "OK"
}
