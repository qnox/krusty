import kotlin.coroutines.*

interface Collector<in T> {
    suspend fun emit(value: T)
}

interface Source<out T> {
    suspend fun collect(collector: Collector<T>)
}

fun <T> sourceOf(value: T): Source<T> = object : Source<T> {
    override suspend fun collect(collector: Collector<T>) {
        collector.emit(value)
    }
}

inline fun <T, R> Source<T>.transform(
    crossinline step: suspend Collector<R>.(value: T) -> Unit
): Source<R> = object : Source<R> {
    override suspend fun collect(collector: Collector<R>) {
        this@transform.collect(object : Collector<T> {
            override suspend fun emit(value: T) {
                collector.step(value)
            }
        })
    }
}

inline fun <T, R> Source<T>.mapped(crossinline step: suspend (value: T) -> R): Source<R> =
    transform { value -> emit(step(value)) }

fun joined(source: Source<List<String>>): Source<String> = source.mapped { it.joinToString(":") }

fun <T> single(source: Source<T>): T {
    var captured: T? = null
    var done = false
    val block: suspend () -> Unit = {
        source.collect(object : Collector<T> {
            override suspend fun emit(value: T) {
                captured = value
            }
        })
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) {
        it.getOrThrow()
        done = true
    })
    @Suppress("UNCHECKED_CAST")
    return if (done) captured as T else error("did not complete")
}

fun box(): String {
    val result = single(joined(sourceOf(listOf("a", "b"))))
    return if (result == "a:b") "OK" else result
}
