// A suspend body whose nested statement block ends in a transfer (a non-local `return` out of an
// inlined `run`, a call answering `Nothing`) keeps its suspension points and ends through that
// transfer on every lane.
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

class Success : RuntimeException()

var pending: Continuation<Unit>? = null

suspend fun suspendOnce() {
    suspendCoroutineUninterceptedOrReturn<Unit> {
        pending = it
        COROUTINE_SUSPENDED
    }
}

suspend fun suspendThenThrow(): Nothing {
    suspendOnce()
    throw Success()
}

suspend fun nonLocalReturn(x: Int): Int {
    run {
        if (x > 0) {
            suspendOnce()
            return x + 1
        }
    }
    return -1
}

suspend fun tailCallToNothing(): String {
    try {
        suspendThenThrow()
    } catch (e: Success) {
        return "caught"
    }
}

fun drive(body: suspend () -> Any): Any {
    var result: Any = "unfinished"
    body.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    while (true) {
        val next = pending ?: return result
        pending = null
        next.resume(Unit)
    }
}

fun box(): String {
    val positive = drive { nonLocalReturn(3) }
    if (positive != 4) return "positive $positive"
    val negative = drive { nonLocalReturn(-3) }
    if (negative != -1) return "negative $negative"
    val caught = drive { tailCallToNothing() }
    if (caught != "caught") return "tail $caught"
    return "OK"
}
