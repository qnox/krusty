package fixture.suspendsharedfield

import kotlin.coroutines.Continuation
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

class Pause {
    var waiting: Continuation<Unit>? = null
}

private suspend fun pause(slot: Pause): Unit =
    suspendCoroutineUninterceptedOrReturn { continuation ->
        slot.waiting = continuation
        COROUTINE_SUSPENDED
    }

private suspend inline fun across(slot: Pause, step: () -> Unit) {
    step()
    pause(slot)
    step()
}

suspend fun accumulate(seed: Int, slot: Pause): Int {
    var total = seed
    val updater = object {
        suspend fun update() {
            across(slot) { total += 3 }
        }
    }
    updater.update()
    return total
}
