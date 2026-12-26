import kotlin.coroutines.*

suspend fun step(i: Int) {
    suspendCoroutine<Unit> { it.resume(Unit) }
}

suspend fun succeeded(): Boolean = runCatching { step(2) }.isSuccess

suspend fun failure(): Throwable? = runCatching { step(2); error("boom") }.exceptionOrNull()

fun box(): String {
    var result = "fail"
    suspend {
        val ok = succeeded()
        val problem = failure()
        result = if (ok && problem?.message == "boom") "OK" else "$ok $problem"
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return result
}
