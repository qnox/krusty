// KT: a suspend lambda's class is not a subclass, so a protected member its enclosing class
// inherits through a dependency's intermediate class is reached through an accessor on that class.
// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt
package library

abstract class Base {
    protected val port: Int = 5
    protected fun helper(): Int = 7
}

abstract class Intermediate : Base()

// MODULE: main(lib)
// FILE: main.kt
package app

import library.Intermediate
import kotlin.coroutines.*

fun runNow(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

class Caller : Intermediate() {
    var seen = ""

    fun read() = runNow {
        seen = "$port ${helper()}"
    }
}

fun box(): String {
    val caller = Caller()
    caller.read()
    return if (caller.seen == "5 7") "OK" else caller.seen
}
