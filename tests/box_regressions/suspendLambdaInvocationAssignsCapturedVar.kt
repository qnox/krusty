// A captured variable assigned from a suspend lambda's spliced invocation: kotlinc has the
// variable's holder on the stack before the invocation, so it is saved ahead of the lambda's own
// parameters, and the locals and spill fields are numbered in that order.
import kotlin.coroutines.*

class Sink { suspend fun write(size: Int): Any = size }

suspend inline fun read(crossinline block: suspend (Int) -> Any): Any {
    var result: Any = ""
    run { result = block(3); result }
    return result
}

suspend fun copy(sink: Sink): Any = read { sink.write(it) }

fun box(): String {
    var observed: Any = ""
    suspend {
        observed = copy(Sink())
    }.startCoroutine(object : Continuation<Unit> {
        override val context: CoroutineContext = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
    })
    return if (observed == 3) "OK" else "fail: $observed"
}
