import kotlin.coroutines.*

private suspend fun <T> scoped(block: suspend () -> T): T = block()

private suspend inline fun <T> once(crossinline step: suspend () -> T): T =
    scoped { step() }

private fun <T> blocking(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

private class Counter(private var next: String) {
    fun counted(): String = blocking { once { next } }
}

fun box(): String {
    val counted = Counter("OK").counted()
    return if (counted == "OK") "OK" else "Fail: $counted"
}
