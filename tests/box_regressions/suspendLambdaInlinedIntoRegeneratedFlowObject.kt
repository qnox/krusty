// WITH_STDLIB
import kotlin.coroutines.*

interface Flow<out T> {
    suspend fun collect(collector: FlowCollector<T>)
}

fun interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

inline fun <T> unsafeFlow(crossinline block: suspend FlowCollector<T>.() -> Unit): Flow<T> {
    return object : Flow<T> {
        override suspend fun collect(collector: FlowCollector<T>) {
            collector.block()
        }
    }
}

inline fun <T, R> Flow<T>.mapEach(
    crossinline transform: suspend FlowCollector<R>.(value: T) -> Unit
): Flow<R> = unsafeFlow {
    collect { value -> return@collect transform(value) }
}

suspend fun <T> Flow<T>.twice(action: suspend (T) -> Unit) {
    collect { value -> action(value); action(value) }
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder {
        unsafeFlow { emit("O") }
            .mapEach<String, String> { emit(it + "K") }
            .twice { result += it }
    }
    return if (result == "OKOK") "OK" else "FAIL: $result"
}
