import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

var log = ""

suspend fun leaf(x: Int): Int {
    log += x
    return x
}

suspend fun returnsEarly(c: Boolean, d: Int) {
    if (c) {
        leaf(d)
        return
    }
}

suspend fun returnsEarlyThenContinues(c: Boolean, d: Int) {
    if (c) {
        leaf(d)
        return
    }
    leaf(d + 1)
}

fun run(body: suspend () -> Unit) {
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    run {
        returnsEarly(true, 1)
        returnsEarly(false, 2)
        returnsEarlyThenContinues(true, 3)
        returnsEarlyThenContinues(false, 4)
    }
    return if (log == "135") "OK" else "wrong: $log"
}
