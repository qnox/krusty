// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

suspend inline fun <T> suspendWith(crossinline value: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { continuation -> value() }

suspend fun tailText(): String = suspendWith { "a" }

suspend fun otherTailText(): String = suspendWith { "c" }

suspend fun storedText(): String {
    val text = suspendWith { "b" }
    return text
}

suspend fun otherStoredText(): String {
    val text = suspendWith { "d" }
    return text
}

suspend fun all(): String {
    val first = tailText()
    val second = otherTailText()
    val third = storedText()
    val fourth = otherStoredText()
    return first + second + third + fourth
}

fun box(): String {
    var result = ""
    ::all.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == "acbd") "OK" else "Fail: $result"
}
