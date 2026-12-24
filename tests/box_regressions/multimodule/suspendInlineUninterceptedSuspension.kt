// WITH_STDLIB
// A library's suspend inline function suspends through `suspendCoroutineUninterceptedOrReturn`,
// and a library suspend function calls it. The program calls both, and each call suspends through
// the caller's own continuation.
// MODULE: lib
// FILE: Library.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

class Slot {
    var waiting: Continuation<Int>? = null
}

suspend inline fun <T> suspendAndRegister(crossinline register: (Continuation<T>) -> Unit): T =
    suspendCoroutineUninterceptedOrReturn { continuation ->
        register(continuation)
        COROUTINE_SUSPENDED
    }

suspend fun await(slot: Slot): Int = suspendAndRegister<Int> { slot.waiting = it } + 1

// MODULE: main(lib)
// FILE: main.kt
import fixture.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

fun box(): String {
    val first = Slot()
    val second = Slot()
    var result = ""
    val body: suspend () -> String = {
        val awaited = await(first)
        val direct = suspendAndRegister<Int> { second.waiting = it }
        "$awaited,$direct"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != "") return "completed early: $result"
    first.waiting!!.resume(41)
    if (result != "") return "completed after the first resume: $result"
    second.waiting!!.resume(7)
    return if (result == "42,7") "OK" else result
}
