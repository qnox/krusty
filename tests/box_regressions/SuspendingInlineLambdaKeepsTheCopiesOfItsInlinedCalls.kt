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

suspend fun trimmed(words: List<String>, slot: Pause): List<String> = words.map { word ->
    val kept = word.takeIf { it.isNotEmpty() } ?: "-"
    pause(slot)
    kept
}

suspend fun lengths(words: List<String>, slot: Pause): List<Int> = words.map { word ->
    val kept = word.takeIf { it.isNotEmpty() } ?: ""
    pause(slot)
    kept.length + word.length
}

fun box(): String {
    val slot = Pause()
    var result: List<String>? = null
    var sizes: List<Int>? = null
    val body: suspend () -> Unit = {
        result = trimmed(listOf("a", "", "bc"), slot)
        sizes = lengths(listOf("a", "", "bc"), slot)
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    var resumed = 0
    while (result == null || sizes == null) {
        val waiting = slot.waiting ?: return "did not suspend"
        slot.waiting = null
        waiting.resume(Unit)
        resumed++
    }
    if (resumed != 6) return "resumed $resumed"
    if (result != listOf("a", "-", "bc")) return "wrong: $result"
    return if (sizes == listOf(2, 0, 4)) "OK" else "wrong sizes: $sizes"
}
