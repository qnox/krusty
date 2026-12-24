import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

private suspend fun example(inner: suspend String.() -> String): String =
    suspendCoroutineUninterceptedOrReturn { inner.startCoroutineUninterceptedOrReturn("O", it) }

fun box(): String {
    var answer = "pending"
    val call: suspend () -> String = { example { this + "K" } }
    call.startCoroutine(Continuation(EmptyCoroutineContext) { answer = it.getOrThrow() })
    return answer
}
