// WITH_STDLIB
// Two functions of a dependency expand the same suspend inline function, whose body suspends
// through an unintercepted suspension block, in one compilation of the consumer.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

suspend inline fun <T> suspendWith(crossinline block: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { continuation -> block() }

suspend fun first(): String = suspendWith { "a" }

suspend fun second(): String = suspendWith { "b" }

suspend fun third(): Int = suspendWith { 1 }

suspend fun fourth(): Int = suspendWith { 2 }

// MODULE: main(lib)
// FILE: main.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import lib.first
import lib.fourth
import lib.second
import lib.third

fun box(): String {
    var total = ""
    val completion = Continuation<Unit>(EmptyCoroutineContext) { it.getOrThrow() }
    val addFirst: suspend () -> Unit = { total += first() }
    val addSecond: suspend () -> Unit = { total += second() }
    var sum = 0
    val addThird: suspend () -> Unit = { sum += third() }
    val addFourth: suspend () -> Unit = { sum += fourth() }
    addFirst.startCoroutine(completion)
    addSecond.startCoroutine(completion)
    addThird.startCoroutine(completion)
    addFourth.startCoroutine(completion)
    return if (total == "ab" && sum == 3) "OK" else "fail: $total $sum"
}
