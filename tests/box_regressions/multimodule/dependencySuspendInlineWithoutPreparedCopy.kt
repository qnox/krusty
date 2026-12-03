// A library's suspend inline function suspends through `suspendCoroutineUninterceptedOrReturn`,
// and a library suspend function calls it, as a coroutine library's `awaitCancellation` calls
// `suspendCancellableCoroutine`. One call returns immediately and two suspend through the
// caller's own continuation. Every lane runs it from krusty's own library;
// `klib_raw_suspend_inline_e2e.rs` (Native) and `wasm_dependency_constructor_exports.rs` (Wasm)
// link it against a library serialized without a prepared copy, as a producer before Kotlin
// 2.4.20 serialized one.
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

suspend inline fun <T> readOrSuspend(crossinline read: (Continuation<T>) -> Any?): T =
    suspendCoroutineUninterceptedOrReturn { continuation -> read(continuation) }

suspend fun await(slot: Slot): Int = readOrSuspend<Int> {
    slot.waiting = it
    COROUTINE_SUSPENDED
} + 1

// MODULE: main(lib)
// FILE: main.kt
import fixture.*
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

fun box(): String {
    val first = Slot()
    val second = Slot()
    var result = ""
    val body: suspend () -> String = {
        val immediate = readOrSuspend<Int> { 19 }
        val awaited = await(first)
        val direct = readOrSuspend<Int> {
            second.waiting = it
            COROUTINE_SUSPENDED
        }
        "$immediate,$awaited,$direct"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != "") return "completed early: $result"
    first.waiting!!.resume(41)
    if (result != "") return "completed after the first resume: $result"
    second.waiting!!.resume(7)
    return if (result == "19,42,7") "OK" else result
}
