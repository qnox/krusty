import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.Continuation
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext

interface Timer {
    fun schedule(): String
}

abstract class Dispatcher : AbstractCoroutineContextElement(ContinuationInterceptor), ContinuationInterceptor {
    override fun <T> interceptContinuation(continuation: Continuation<T>): Continuation<T> = continuation
}

abstract class Loop : Dispatcher()

class LoopImpl : Loop(), Timer {
    override fun schedule(): String = "scheduled"
}

fun box(): String {
    val loop = LoopImpl()
    val element: CoroutineContext.Element = loop
    if (element.get(ContinuationInterceptor) !== loop) return "fail element get"
    val context: CoroutineContext = loop
    if (context[ContinuationInterceptor] !== loop) return "fail context get"
    val interceptor: ContinuationInterceptor = loop
    if (interceptor[ContinuationInterceptor] !== loop) return "fail interceptor get"
    if ((loop as Timer).schedule() != "scheduled") return "fail schedule"
    if (element.minusKey(ContinuationInterceptor) !== kotlin.coroutines.EmptyCoroutineContext) return "fail minusKey"
    return "OK"
}
