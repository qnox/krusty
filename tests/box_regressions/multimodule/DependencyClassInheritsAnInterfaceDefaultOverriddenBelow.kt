// A library class inherits the default of `CoroutineContext.Element.get`, and another library class
// inherits the override of it that `ContinuationInterceptor` declares: a call of the member through
// the element type enters the default of the receiver's own class.
// MODULE: lib
import kotlin.coroutines.Continuation
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext

object PlainKey : CoroutineContext.Key<Plain>

class Plain : CoroutineContext.Element {
    override val key: CoroutineContext.Key<*> get() = PlainKey
}

class Dispatcher : ContinuationInterceptor {
    override val key: CoroutineContext.Key<*> get() = ContinuationInterceptor
    override fun <T> interceptContinuation(continuation: Continuation<T>): Continuation<T> = continuation
}

fun newPlain(): CoroutineContext.Element = Plain()

fun newDispatcher(): CoroutineContext.Element = Dispatcher()

// MODULE: main(lib)
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext

fun same(first: Any?, second: Any?): Boolean = first === second

fun box(): String {
    val plain = newPlain()
    if (!same(plain.get(PlainKey), plain)) return "plain get: ${plain.get(PlainKey)}"
    if (plain.get(ContinuationInterceptor) != null) return "plain get of the interceptor key"

    val dispatcher = newDispatcher()
    if (!same(dispatcher.get(ContinuationInterceptor), dispatcher)) return "dispatcher get"
    if (dispatcher.get(PlainKey) != null) return "dispatcher get of the plain key"

    val context: CoroutineContext = plain + dispatcher
    if (!same(context[PlainKey], plain)) return "context plain: ${context[PlainKey]}"
    if (!same(context[ContinuationInterceptor], dispatcher)) return "context dispatcher"
    return "OK"
}
