import kotlin.coroutines.*

class Context(val active: Boolean)

suspend fun current(): Context = suspendCoroutine { it.resume(Context(true)) }

suspend fun probe(): Boolean = runCatching { current().active }.getOrThrow()

fun box(): String {
    var seen = false
    suspend { seen = probe() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (seen) "OK" else "FAIL"
}
