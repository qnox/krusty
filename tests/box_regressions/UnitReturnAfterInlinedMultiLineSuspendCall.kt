import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

var counter = 0

class Pause {
    var waiting: Continuation<Unit>? = null
}

private suspend fun pause(slot: Pause): Unit = suspendCoroutineUninterceptedOrReturn { continuation ->
    slot.waiting = continuation
    COROUTINE_SUSPENDED
}

private suspend inline fun across(slot: Pause, step: () -> Unit) {
    step()
    pause(slot)
    step()
}

suspend fun top(slot: Pause) { across(slot) { counter++ } }

fun box(): String {
    val slot = Pause()
    var done = false
    val body: suspend () -> Unit = { top(slot) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow(); done = true })
    if (done) return "completed early"
    val waiting = slot.waiting ?: return "did not suspend"
    waiting.resume(Unit)
    return if (done && counter == 2) "OK" else "wrong: $done $counter"
}
