import kotlin.coroutines.*

suspend fun step(i: Int) {
    suspendCoroutine<Unit> { it.resume(Unit) }
}

// The value of the inlined block is `error(..)`, a `Nothing` that the coroutine split spills into a
// slot of the state machine and then reads back where a reference is expected.
suspend fun failure(): Throwable? = runCatching { step(2); error("boom") }.exceptionOrNull()

suspend fun recovered(): Int =
    try {
        step(1)
        error("boom")
    } catch (e: IllegalStateException) {
        7
    }

fun box(): String {
    var result = "fail"
    suspend {
        val problem = failure()
        val value = recovered()
        result = if (problem?.message == "boom" && value == 7) "OK" else "$problem $value"
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
