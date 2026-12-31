// kotlinc keeps a suspend inline function's marked body for the callers that inline it. In that
// body a captured cell assigned from a value that contains a suspension point is loaded into a
// local first and stored after the call, for a suspend lambda and for a SAM object alike, whether
// the value is the call itself, a compound assignment's operand or an operand of a larger value.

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

suspend inline fun addTwice(n: Int, crossinline op: suspend (Int) -> Int): Int {
    var total = 0
    val step: suspend () -> Unit = { total += op(n) }
    step()
    step()
    return total
}

suspend inline fun assignTwice(n: Int, crossinline op: suspend (Int) -> Int): Int {
    var total = 0
    val step: suspend () -> Unit = { total = op(n) + total }
    step()
    step()
    return total
}

suspend inline fun assignPlain(n: Int, crossinline op: suspend (Int) -> Int): Int {
    var total = 0
    val step: suspend () -> Unit = { total = op(n) }
    step()
    return total
}

fun box(): String = "OK"
