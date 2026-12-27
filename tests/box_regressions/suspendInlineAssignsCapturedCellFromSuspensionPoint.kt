// WITH_STDLIB
// kotlinc keeps a suspend inline function's marked body for the callers that inline it. In that
// body a captured cell assigned from a value that holds a suspension point is loaded into a local
// first and stored after the call, for a suspend lambda and for a SAM object alike: for the call
// itself, for `+=` of it, and for a plain `=`.
import kotlin.coroutines.*

fun interface Sink<T> { suspend fun emit(v: T) }
interface Src<T> { suspend fun collect(s: Sink<T>) }

suspend inline fun <R> Src<Long>.foldInto(initial: R, crossinline operation: suspend (R, Long) -> R): R {
    var accumulator = initial
    collect(Sink { value -> accumulator = operation(accumulator, value) })
    return accumulator
}

suspend inline fun <R> twice(initial: R, crossinline operation: suspend (R) -> R): R {
    var accumulator = initial
    val step: suspend () -> Unit = { accumulator = operation(accumulator) }
    step()
    step()
    return accumulator
}

suspend inline fun Src<Long>.addInto(initial: Long, crossinline operation: suspend (Long) -> Long): Long {
    var total = initial
    collect(Sink { value -> total += operation(value) })
    return total
}

suspend inline fun setFrom(initial: Int, crossinline operation: suspend (Int) -> Int): Int {
    var total = initial
    val step: suspend (Int) -> Unit = { n -> total = operation(n) }
    step(3)
    return total
}

class Numbers(private val values: List<Long>) : Src<Long> {
    override suspend fun collect(s: Sink<Long>) {
        for (value in values) s.emit(value)
    }
}

suspend fun later(x: Int): Int = suspendCoroutine { c -> c.resume(x) }

fun box(): String {
    var result = "not run"
    val body: suspend () -> Unit = {
        val numbers = Numbers(listOf(1L, 2L, 3L))
        val folded = numbers.foldInto("") { text, value -> text + later(value.toInt()) }
        val doubled = twice(1) { n -> later(n) * 2 }
        val added = numbers.addInto(10L) { value -> later(value.toInt()).toLong() * 10 }
        val set = setFrom(1) { n -> later(n) + 40 }
        result = if (folded == "123" && doubled == 4 && added == 70L && set == 43) "OK" else "$folded $doubled $added $set"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
