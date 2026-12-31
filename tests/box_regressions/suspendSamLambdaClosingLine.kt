// WITH_STDLIB
// A multi-line suspend SAM lambda ends on its closing brace: the return after its last suspension
// call takes that line, not the line of the call.
import kotlin.coroutines.*

fun interface Sink<in T> {
    suspend fun emit(value: T)
}

suspend fun use(sink: Sink<String>) {
    sink.emit("a")
}

suspend fun twice(action: suspend (String) -> Unit) {
    use { value ->
        action(value)
        action(value)
    }
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder { twice { result += it } }
    return if (result == "aa") "OK" else "FAIL: $result"
}
