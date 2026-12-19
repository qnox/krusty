// WITH_STDLIB
// WITH_COROUTINES
// MODULE: lib
// FILE: Library.kt
package fixture

fun interface Given<T> {
    suspend fun given(): T
}

typealias GivenLambda<T, R> = suspend Given<T>.() -> R

class Handler(val lambda: GivenLambda<*, *> = {}) {
    suspend fun run(source: Given<*>): Any? = source.lambda()
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

import helpers.*
import kotlin.coroutines.*

fun builder(c: suspend () -> Unit) {
    c.startCoroutine(EmptyContinuation)
}

fun box(): String {
    var result = "FAIL"
    builder {
        Handler(lambda = { result = this.given() as String; null }).run { "OK" }
    }
    return result
}
