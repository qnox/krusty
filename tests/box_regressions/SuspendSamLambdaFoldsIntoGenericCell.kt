// WITH_STDLIB
import kotlin.coroutines.*

fun interface Sink<T> { suspend fun emit(v: T) }
interface Src<T> { suspend fun collect(s: Sink<T>) }

suspend inline fun <R> Src<Long>.fold2(initial: R, crossinline operation: suspend (R, Long) -> R): R {
    var accumulator = initial
    collect(Sink { value -> accumulator = operation(accumulator, value) })
    return accumulator
}

suspend fun total(s: Src<Long>): Long = s.fold2(0L) { sum, v -> sum + v }

fun box(): String {
    val source = object : Src<Long> {
        override suspend fun collect(s: Sink<Long>) { s.emit(2L); s.emit(3L) }
    }
    var result = -1L
    suspend { result = total(source) }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == 5L) "OK" else "fail $result"
}
