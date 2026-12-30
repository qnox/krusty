import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

class Pause {
    var waiting: Continuation<Unit>? = null
}

private suspend fun pause(slot: Pause): Unit = suspendCoroutineUninterceptedOrReturn { continuation ->
    slot.waiting = continuation
    COROUTINE_SUSPENDED
}

private suspend inline fun across(slot: Pause, step: () -> Unit) { step(); pause(slot); step() }

suspend fun accumulate(seed: Int, slot: Pause): Int {
    var total = seed
    val updater = object { suspend fun update() { across(slot) { total += 3 } } }
    updater.update()
    return total
}

fun box(): String {
    val slot = Pause()
    var result = -1
    val body: suspend () -> Int = { accumulate(1, slot) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != -1) return "completed early"
    val waiting = slot.waiting ?: return "did not suspend"
    waiting.resume(Unit)
    return if (result == 7) "OK" else "wrong: $result"
}
