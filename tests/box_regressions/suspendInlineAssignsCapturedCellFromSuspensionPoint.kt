// kotlinc keeps a suspend inline function's marked body for the callers that inline it. In that
// body a captured cell assigned from a suspension point is loaded into a local first and stored
// after the call, for a suspend lambda and for a SAM object alike.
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

fun box(): String = "OK"
