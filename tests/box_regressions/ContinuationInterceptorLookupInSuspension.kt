// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Dispatcher(val onIntercept: () -> Unit) :
    AbstractCoroutineContextElement(ContinuationInterceptor), ContinuationInterceptor {
    override fun <T> interceptContinuation(continuation: Continuation<T>): Continuation<T> {
        onIntercept()
        return continuation
    }
}

suspend fun suspendHere(): String = suspendCoroutineUninterceptedOrReturn { x ->
    x.resume("OK")
    COROUTINE_SUSPENDED
}

fun box(): String {
    var intercepted = 0
    var result: String? = null
    val completion = object : Continuation<String> {
        override val context: CoroutineContext = Dispatcher { intercepted++ }
        override fun resumeWith(value: Result<String>) {
            result = value.getOrThrow()
        }
    }
    val lookedUp: ContinuationInterceptor? = completion.context[ContinuationInterceptor]
    if (lookedUp == null) return "Fail: the interceptor is not found in the context"
    val suspended: suspend () -> String = { suspendHere() }
    val started = suspended.startCoroutineUninterceptedOrReturn(completion)
    val answer = if (started === COROUTINE_SUSPENDED) result else started
    if (answer != "OK") return "Fail: $answer"
    return if (intercepted == 0) "OK" else "Fail: intercepted $intercepted times"
}
