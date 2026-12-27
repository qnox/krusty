import kotlin.coroutines.*

interface Flow<T> {
    suspend fun collect(collector: FlowCollector<T>)
}

interface FlowCollector<T> {
    suspend fun emit(value: T)
}

class W(val v: Int)

inline fun <T, R> Flow<T>.map(crossinline transform: suspend (T) -> R): Flow<R> = object : Flow<R> {
    override suspend fun collect(collector: FlowCollector<R>) {
        this@map.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                collector.emit(transform(value))
            }
        })
    }
}

fun <T> flowOf(vararg items: T): Flow<T> = object : Flow<T> {
    override suspend fun collect(collector: FlowCollector<T>) {
        for (item in items) collector.emit(item)
    }
}

fun fromLambda(items: Flow<Int>): Flow<W> = items.map { W(it) }

fun fromReference(items: Flow<Int>): Flow<W> = items.map(::W)

fun <T> blocking(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    var out = ""
    blocking {
        fromLambda(flowOf(1, 2)).collect(object : FlowCollector<W> {
            override suspend fun emit(value: W) {
                out += value.v
            }
        })
        fromReference(flowOf(3, 4)).collect(object : FlowCollector<W> {
            override suspend fun emit(value: W) {
                out += value.v
            }
        })
    }
    return if (out == "1234") "OK" else "FAIL $out"
}
