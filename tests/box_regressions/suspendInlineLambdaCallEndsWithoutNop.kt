// WITH_STDLIB
// WITH_COROUTINES
import helpers.*
import kotlin.coroutines.*

var seen = 0

suspend inline fun run2(x: Int, action: suspend (Int) -> Unit): Unit = action(x)

suspend fun check() {
    run2(41) { seen = it + 1 }
}

fun builder(c: suspend () -> Unit) {
    c.startCoroutine(EmptyContinuation)
}

fun box(): String {
    builder { check() }
    return if (seen == 42) "OK" else "FAIL: $seen"
}
