// WITH_STDLIB
// A returned conditional whose branch is a generic library suspension: the result crosses the
// declaration's checked read and the substituted type's, and kotlinc returns the callee's
// result as it is from each branch.

// MODULE: lib
// FILE: Library.kt
package library

interface Slot<T> {
    suspend fun await(): T
}

// MODULE: main(lib)
// FILE: Main.kt
import library.Slot
import kotlin.coroutines.*

suspend fun settle() {}

@Suppress("UNCHECKED_CAST")
suspend fun <T : Any> pick(winner: Any?, compute: suspend () -> T): T {
    settle()
    return if (winner != null) {
        (winner as Slot<T>).await()
    } else {
        compute()
    }
}

fun box(): String {
    var result = "not run"
    val slot = object : Slot<String> {
        override suspend fun await(): String = "OK"
    }
    suspend { pick<String>(slot) { "no" } }.startCoroutine(Continuation(EmptyCoroutineContext) {
        result = it.getOrThrow()
    })
    return result
}
