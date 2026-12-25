import kotlin.coroutines.*

fun interface Sink<T> { suspend fun emit(v: T) }
interface Src<T> { suspend fun collect(s: Sink<T>) }

suspend inline fun <R> Src<Long>.fold2(initial: R, crossinline operation: suspend (R, Long) -> R): R {
    var accumulator = initial
    collect(Sink { value -> accumulator = operation(accumulator, value) })
    return accumulator
}

suspend inline fun <R> again(initial: R, crossinline op: suspend (R) -> R): R {
    var accumulator = initial
    val step: suspend () -> Unit = { accumulator = op(accumulator) }
    step()
    step()
    return accumulator
}

fun box(): String {
    var result = ""
    val source = object : Src<Long> {
        override suspend fun collect(s: Sink<Long>) { s.emit(2L); s.emit(3L) }
    }
    suspend {
        result = "${source.fold2(0L) { sum, value -> sum + value }} ${again(5L) { it + 1 }}"
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "5 7") "OK" else result
}
