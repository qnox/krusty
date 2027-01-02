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

suspend fun asAny(s: Src<Long>): Any = s.fold2<Long>(0L) { sum, v -> sum + v }

fun box(): String {
    val source = object : Src<Long> {
        override suspend fun collect(s: Sink<Long>) { s.emit(2L); s.emit(3L) }
    }
    var result = -1L
    var boxed: Any = ""
    suspend {
        result = total(source)
        boxed = asAny(source)
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (result != 5L) return "fail $result"
    return if (boxed == 5L) "OK" else "fail any $boxed"
}
