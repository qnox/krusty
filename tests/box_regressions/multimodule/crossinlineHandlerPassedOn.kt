// WITH_STDLIB
// A dependency's inline function hands its crossinline lambda on to another inline function and
// invokes it again inside the lambda it passes there, from another module.
// MODULE: lib
// FILE: Library.kt
package lib

inline fun <S> loopOn(handler: () -> S, action: (S) -> Int): Int = action(handler())

inline fun advance(crossinline handler: () -> Int, step: Int): Int =
    loopOn(handler) { current -> if (handler() == current) current + step else -1 }

// MODULE: main(lib)
// FILE: main.kt
import lib.advance

fun box(): String {
    var reads = 0
    val next = advance({ reads += 1; 40 }, 2)
    if (next != 42) return "fail: $next"
    if (reads != 2) return "fail: reads $reads"
    return "OK"
}
