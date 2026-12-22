import kotlin.coroutines.*

var pending: Any? = null
var trace = ""

fun join(head: Any?, value: Any?, tail: Any?): String = "$head$value$tail"

suspend fun head(): String = suspendCoroutine { continuation ->
    trace += "head;"
    continuation.resume("O")
}

suspend fun stored(tail: String): String {
    val first = head()
    val second = suspendCoroutine<Any?> { continuation ->
        trace += "suspended;"
        pending = continuation
    }
    return join(first, second, tail)
}

class Completion : Continuation<String> {
    override val context: CoroutineContext
        get() = EmptyCoroutineContext

    override fun resumeWith(result: Result<String>) {
        trace += result.getOrThrow()
    }
}

fun box(): String {
    val body: suspend () -> String = { stored("") }
    body.startCoroutine(Completion())
    if (trace != "head;suspended;") return trace
    @Suppress("UNCHECKED_CAST")
    (pending as Continuation<Any?>).resume("K")
    return if (trace == "head;suspended;OK") "OK" else trace
}
