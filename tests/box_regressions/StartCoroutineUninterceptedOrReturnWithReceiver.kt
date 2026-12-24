// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

suspend fun String.withSuffix(): String = this + "!"

suspend fun start(block: suspend String.() -> String): String =
    suspendCoroutineUninterceptedOrReturn { continuation ->
        block.startCoroutineUninterceptedOrReturn("OK", continuation)
    }

fun box(): String {
    var result = "not completed"
    val completion = Continuation<String>(EmptyCoroutineContext) { result = it.getOrThrow() }
    suspend { start { withSuffix() } }.startCoroutine(completion)
    return if (result == "OK!") "OK" else result
}
