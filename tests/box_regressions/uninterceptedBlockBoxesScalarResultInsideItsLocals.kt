// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

suspend fun nextInt(step: Int): Int = suspendCoroutineUninterceptedOrReturn { step }

suspend fun nextLong(step: Long): Long = suspendCoroutineUninterceptedOrReturn { step }

suspend fun nextBoolean(flag: Boolean): Boolean = suspendCoroutineUninterceptedOrReturn { flag }

suspend fun nextText(text: String): String = suspendCoroutineUninterceptedOrReturn { text }

fun box(): String {
    var result = "unset"
    val body: suspend () -> Unit = {
        result = "${nextInt(1)}${nextLong(2L)}${nextBoolean(true)}${nextText("x")}"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "12truex") "OK" else "Unintercepted: $result"
}
