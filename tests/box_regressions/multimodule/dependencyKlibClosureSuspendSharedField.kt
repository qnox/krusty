// WITH_STDLIB
// MODULE: lib
// FILE: Producer.kt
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

// MODULE: main(lib)
// FILE: Main.kt
import fixture.suspendsharedfield.Pause
import fixture.suspendsharedfield.accumulate
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine

fun box(): String {
    val slot = Pause()
    var result: Int? = null
    val body: suspend () -> Int = { accumulate(1, slot) }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    if (result != null) return "completed early"
    val waiting = slot.waiting ?: return "did not suspend"
    waiting.resume(Unit)
    return if (result == 7) "OK" else "wrong shared value: $result"
}
