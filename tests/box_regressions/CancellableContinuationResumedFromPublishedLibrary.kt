// WITH_KOTLINX_COROUTINES
// A coroutine suspends in `suspendCancellableCoroutine` and is resumed from outside, which runs
// `CancellableContinuationImpl.tryResume`. On Native and Wasm that body is lowered from the
// published kotlinx-coroutines KLIB.
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

var saved: CancellableContinuation<Int>? = null

fun box(): String {
    var result = -1
    val body: suspend () -> Unit = {
        result = suspendCancellableCoroutine { continuation -> saved = continuation }
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    val suspended = saved ?: return "not suspended"
    if (result != -1) return "resumed too early: $result"
    suspended.resume(42)
    if (result != 42) return "result: $result"
    return "OK"
}
