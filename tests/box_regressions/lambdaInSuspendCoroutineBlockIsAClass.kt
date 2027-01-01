// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

val postponed = ArrayList<() -> Unit>()
var log = ""

suspend fun resumeLater(value: String): String = suspendCoroutine { continuation ->
    postponed.add { continuation.resume(value) }
}

suspend fun resumeLaterUnintercepted(value: String): String =
    suspendCoroutineUninterceptedOrReturn { continuation ->
        postponed.add {
            log += value
            continuation.resume(value)
        }
        COROUTINE_SUSPENDED
    }

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder {
        result = resumeLater("O") + resumeLaterUnintercepted("K")
    }
    while (postponed.isNotEmpty()) postponed.removeAt(0)()
    return if (result == "OK" && log == "K") "OK" else "FAIL: $result $log"
}
