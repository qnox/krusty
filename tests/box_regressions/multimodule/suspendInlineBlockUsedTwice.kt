// WITH_STDLIB
// Two functions of a dependency expand the same suspend inline function, whose body suspends
// through an unintercepted suspension block, in one compilation of the consumer.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

suspend inline fun <T> suspendWith(crossinline block: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { _ -> block() }

suspend fun first(): Int = suspendWith { 1 }

suspend fun second(): Int = suspendWith { 2 }

// MODULE: main(lib)
// FILE: main.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import lib.first
import lib.second

fun box(): String {
    var total = 0
    val completion = Continuation<Unit>(EmptyCoroutineContext) { it.getOrThrow() }
    val addFirst: suspend () -> Unit = { total += first() }
    val addSecond: suspend () -> Unit = { total += second() }
    addFirst.startCoroutine(completion)
    addSecond.startCoroutine(completion)
    return if (total == 3) "OK" else "fail: $total"
}
