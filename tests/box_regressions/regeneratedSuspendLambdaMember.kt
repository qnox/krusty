// A suspend lambda crossinlined into an anonymous object's suspend member runs inside the copy of
// that object: the member keeps its declaration's erased parameter and reads it at the substituted
// type.
import kotlin.coroutines.*

object EmptyContinuation : Continuation<Unit> {
    override val context: CoroutineContext = EmptyCoroutineContext
    override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}

interface FlowCollector<T> { suspend fun emit(value: T) }

interface Flow<T : Any> { suspend fun collect(collector: FlowCollector<T>) }

object Source : Flow<Int> {
    override suspend fun collect(collector: FlowCollector<Int>) = collector.emit(41)
}

suspend inline fun <T : Any> Flow<T>.collect(crossinline action: suspend (T) -> Unit): Unit =
    collect(object : FlowCollector<T> {
        override suspend fun emit(value: T) = action(value)
    })

var seen = 0

suspend fun check() {
    Source.collect { seen = it + 1 }
}

fun box(): String {
    val block: suspend () -> Unit = { check() }
    block.startCoroutine(EmptyContinuation)
    return if (seen == 42) "OK" else "FAIL: $seen"
}
