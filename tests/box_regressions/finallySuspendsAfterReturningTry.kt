// WITH_STDLIB
// A `finally` whose library inline loop suspends, after a `try` body or catch body that cannot
// complete. kotlinc writes a dead copy of the cleanup there too, which its optimizer removes before
// the coroutine's states are built, so only the live copies of the suspension are states.
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

var log = ""

suspend fun note(tag: String) {
    log += tag
}

suspend fun returning(): Int {
    try {
        return 1
    } finally {
        repeat(2) { note("r") }
    }
}

suspend fun rethrowing(fail: Boolean): Int {
    try {
        if (fail) throw IllegalStateException()
        return 2
    } catch (e: IllegalStateException) {
        throw IllegalArgumentException(e)
    } finally {
        repeat(2) { note("c") }
    }
}

fun launch(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var sum = 0
    launch {
        sum = returning() + rethrowing(false)
        try {
            rethrowing(true)
        } catch (e: IllegalArgumentException) {
            sum += 20
        }
    }
    if (sum != 23) return "sum $sum"
    if (log != "rrcccc") return "log $log"
    return "OK"
}
