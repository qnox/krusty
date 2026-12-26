// MODULE: lib
// FILE: Doubler.kt
package fixture.suspendfunction

import kotlin.coroutines.*

class Doubler : suspend (Int) -> Int {
    override suspend fun invoke(p1: Int): Int = p1 * 2
}

suspend fun apply(function: suspend (Int) -> Int): Int = function(21)

fun applied(): Int {
    var result = -1
    val body: suspend () -> Unit = { result = apply(Doubler()) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.suspendfunction

fun box(): String {
    if (applied() != 42) return "library"
    return "OK"
}
