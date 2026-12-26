// A public inline member of a generic class passes a suspending `if` to a generic call; a generic
// suspend function of another module expands it. The expansion's own type parameter has no
// declaration in that function, so the state machine stores the value at the parameter's bound.

// MODULE: lib
// FILE: Slot.kt
package fixtures

fun <T> keep(value: T): T = value

class Slot<E>(val value: E) {
    inline fun <R> pick(ready: Boolean, onValue: (E) -> R, onSuspend: () -> R): R =
        keep(if (ready) onValue(value) else onSuspend())
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.Slot
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine

suspend fun <E> takeFrom(slot: Slot<E>, ready: Boolean): E =
    slot.pick(ready, { it }, { suspendCoroutine { continuation -> continuation.resume(slot.value) } })

fun box(): String {
    var result = "fail"
    val body: suspend () -> Unit = {
        val a = takeFrom(Slot("O"), true)
        val b = takeFrom(Slot("K"), false)
        result = a + b
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
