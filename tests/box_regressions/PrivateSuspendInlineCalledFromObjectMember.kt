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

private suspend inline fun across(slot: Pause, step: () -> Unit) { step(); pause(slot); step() }

suspend fun twice(slot: Pause): Int {
    val updater = object {
        suspend fun update(): Int {
            across(slot) { counter++ }
            return counter
        }
    }
    return updater.update()
}

fun box(): String {
    val slot = Pause()
    var result = -1
    val body: suspend () -> Int = { twice(slot) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != -1) return "completed early"
    val waiting = slot.waiting ?: return "did not suspend"
    waiting.resume(Unit)
    return if (result == 2 && counter == 2) "OK" else "wrong: $result $counter"
}
