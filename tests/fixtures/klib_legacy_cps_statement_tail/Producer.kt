package fixture.cpsstatementtail

import kotlin.coroutines.Continuation
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume

private var pending: Continuation<Unit>? = null

private suspend fun pause(): Unit = suspendCoroutineUninterceptedOrReturn { continuation ->
    pending = continuation
    COROUTINE_SUSPENDED
}

private inline fun terminal(block: () -> Unit) = block()

interface Task {
    suspend fun collect()
}

private class Collector : Task {
    override suspend fun collect() {
        terminal {
            pause()
            return
        }
    }
}

fun task(): Task = Collector()

fun release() {
    val continuation = pending ?: error("missing continuation")
    pending = null
    continuation.resume(Unit)
}
