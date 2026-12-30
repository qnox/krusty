import kotlin.coroutines.*

fun runIt(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

suspend fun <T> poll(block: suspend () -> T): T = block()

var observed = -1

fun run1() = runIt {
    var calls = 0
    val statuses = listOf("a", "b")
    poll {
        statuses[calls].also { calls++ }
    }
    observed = calls
}

fun box(): String {
    run1()
    return if (observed == 1) "OK" else "fail: $observed"
}
