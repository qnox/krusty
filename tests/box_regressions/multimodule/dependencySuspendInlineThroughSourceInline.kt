// A library's suspend inline function suspends through `suspendCoroutineUninterceptedOrReturn`,
// as kotlinx.coroutines' `suspendCancellableCoroutine` does, and the program wraps it in a suspend
// inline function of its own, as `awaitIt { ... }` helpers do. The closure the library hands the
// primitive returns its value, and that return leaves the closure, not the program's wrapper: the
// wrapper's caller suspends at it, resumes with the registered value, and runs on to its next
// statement.
// WITH_STDLIB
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

// MODULE: main(lib)
// FILE: main.kt
import fixture.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

suspend inline fun <T> awaitIt(crossinline register: (Continuation<T>) -> Unit): T =
    suspendAndRegister<T> { register(it) }

suspend fun twice(slot: Slot, log: StringBuilder): Int {
    log.append("a")
    val first = awaitIt<Int> { slot.waiting = it }
    log.append("b$first")
    val second = awaitIt<Int> { slot.waiting = it }
    log.append("c$second")
    return first + second
}

fun box(): String {
    val slot = Slot()
    val log = StringBuilder()
    var result = -1
    val body: suspend () -> Int = { twice(slot, log) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (log.toString() != "a") return "did not suspend at the first await: $log"
    slot.waiting!!.resume(40)
    if (log.toString() != "ab40") return "did not suspend at the second await: $log"
    slot.waiting!!.resume(2)
    return if (log.toString() == "ab40c2" && result == 42) "OK" else "$log $result"
}
