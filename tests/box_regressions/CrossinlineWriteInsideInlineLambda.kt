import kotlin.coroutines.*

interface Sink {
    fun put(value: Int)
}

inline fun sinkOf(crossinline write: (Int) -> Unit): Sink =
    object : Sink {
        override fun put(value: Int) = write(value)
    }

fun box(): String {
    var written = -1
    5.let { _ -> sinkOf { written = it }.put(7) }
    if (written != 7) return "own inline function: $written"

    var sum = -1
    5.let { base -> sinkOf { sum = it + base }.put(7) }
    if (sum != 12) return "reads the lambda's parameter: $sum"

    var result = -1
    5.let { _ ->
        Continuation<Int>(EmptyCoroutineContext) { result = it.getOrThrow() }.resume(8)
    }
    if (result != 8) return "Continuation: $result"
    return "OK"
}
