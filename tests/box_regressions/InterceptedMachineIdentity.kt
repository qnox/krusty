// A suspended coroutine's machine is intercepted once per interceptor: `intercepted()` returns
// the same instance every time, resuming it hands that instance to the interceptor's release hook
// after the coroutine completes, and a machine that finishes without suspending is never released.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var suspended: Continuation<String>? = null
var interceptions = 0
var released: Continuation<*>? = null
var releases = 0
var result: Result<String>? = null

class Wrapper<T>(val inner: Continuation<T>) : Continuation<T> {
    override val context: CoroutineContext get() = inner.context
    override fun resumeWith(result: Result<T>) = inner.resumeWith(result)
}

object Interceptor : AbstractCoroutineContextElement(ContinuationInterceptor), ContinuationInterceptor {
    override fun <T> interceptContinuation(continuation: Continuation<T>): Continuation<T> {
        interceptions++
        return Wrapper(continuation)
    }

    override fun releaseInterceptedContinuation(continuation: Continuation<*>) {
        releases++
        released = continuation
    }
}

suspend fun suspendHere(): String = suspendCoroutineUninterceptedOrReturn { x ->
    suspended = x
    COROUTINE_SUSPENDED
}

fun box(): String {
    val completion = object : Continuation<String> {
        override val context: CoroutineContext get() = Interceptor
        override fun resumeWith(r: Result<String>) { result = r }
    }
    val body: suspend () -> String = { suspendHere() + "K" }
    val started = body.startCoroutineUninterceptedOrReturn(completion)
    if (started !== COROUTINE_SUSPENDED) return "fail not suspended: $started"
    if (interceptions != 0) return "fail early interception: $interceptions"

    val machine = suspended ?: return "fail no machine"
    val first = machine.intercepted()
    val second = machine.intercepted()
    if (first === machine) return "fail machine is its own interception"
    if (first !== second) return "fail intercepted twice returned two instances"
    if (interceptions != 1) return "fail interceptions: $interceptions"
    if (releases != 0) return "fail early release: $releases"

    val okResult: Result<String> = Result.success("O")
    first.resumeWith(okResult)
    if (result?.getOrNull() != "OK") return "fail result: $result"
    if (releases != 1) return "fail releases: $releases"
    if (released !== first) return "fail released a different instance"
    return "OK"
}
