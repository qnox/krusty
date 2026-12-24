import kotlin.coroutines.*

private suspend fun <T> scoped(block: suspend () -> T): T = block()

private suspend inline fun <T> twice(crossinline step: suspend () -> T): String {
    val first = step()
    val second = scoped { step() }
    return "$first$second"
}

private fun <T> blocking(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

private class Counter(private var next: String) {
    fun counted(): String = blocking { twice { next } }
}

fun box(): String {
    val counted = Counter("K").counted()
    return if (counted == "KK") "OK" else "Fail: $counted"
}
