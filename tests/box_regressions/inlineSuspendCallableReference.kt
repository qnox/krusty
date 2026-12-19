// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

private object Done : Continuation<Unit> {
    override val context: CoroutineContext get() = EmptyCoroutineContext
    override fun resumeWith(result: Result<Unit>) {
        result.getOrThrow()
    }
}

fun runSuspend(c: suspend () -> Unit) {
    c.startCoroutine(Done)
}

var log = ""

fun record() {
    log += "O"
}

fun Int.appendFromReceiver() {
    log += if (this == 1) "K" else "!"
}

suspend inline fun invokeZero(fn: suspend () -> Unit) { fn() }

suspend inline fun invokeReceiver(fn: suspend Int.() -> Unit) { 1.fn() }

fun box(): String {
    runSuspend {
        invokeZero(::record)
        invokeReceiver(Int::appendFromReceiver)
    }
    return log
}
