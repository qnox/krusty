// WITH_STDLIB
// MODULE: lib
// FILE: lib.kt
package lib

inline fun twice(f: () -> Int): Int = f() + f()

inline fun plus1(x: Int): Int = x + 1

fun use(x: Int): Int = plus1(x) + twice { x }

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String = if (use(2) == 7) "OK" else "FAIL ${use(2)}"
