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

fun main() {
    check(box() == "OK")
    println("OK")
}
