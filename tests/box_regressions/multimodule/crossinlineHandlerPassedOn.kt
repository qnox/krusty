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

// MODULE: main(lib)
// FILE: main.kt
import lib.advance
import lib.find

fun box(): String {
    var reads = 0
    if (!advance({ reads += 1; reads * 10 }, 25)) return "fail: advance"
    if (reads != 5) return "fail: advance reads $reads"
    reads = 0
    if (find({ reads += 1; reads * 10 }, 25) != 25) return "fail: find"
    if (reads != 5) return "fail: find reads $reads"
    return "OK"
}
