// WITH_STDLIB
// A dependency's data class with a nullable function-typed property: its generated hashCode calls
// `kotlin.Function3.hashCode`, a fake override no library serializes, as kotlinx.coroutines'
// CompletedContinuation (onCancellation: ((Throwable, R, CoroutineContext) -> Unit)?) does,
// reached from suspendCancellableCoroutine through CancellableContinuationImpl.cancelCompletedResult.
// MODULE: lib
// FILE: lib.kt
package lib

data class Completed<R>(
    val result: R,
    val onCancellation: ((cause: Throwable, value: R, tag: String) -> Unit)? = null,
)

fun hashOf(value: String): Int = Completed(value, { _, _, _ -> }).hashCode()

// MODULE: main(lib)
// FILE: main.kt
import lib.hashOf

fun box(): String {
    hashOf("x")
    return "OK"
}
