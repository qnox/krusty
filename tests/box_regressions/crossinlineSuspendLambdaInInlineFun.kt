import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

private val pending = mutableListOf<Continuation<Unit>>()

private suspend fun yieldStep() {
    suspendCoroutineUninterceptedOrReturn<Unit> { cont ->
        pending.add(cont)
        COROUTINE_SUSPENDED
    }
}

private suspend fun <T> myCoroutineScope(block: suspend () -> T): T = block()

private suspend fun <T> myAsync(shouldYield: Boolean, block: suspend () -> T): T {
    if (shouldYield) yieldStep()
    return block()
}

private suspend inline fun <T, U> List<T>.mapConcurrent(
    shouldYield: Boolean,
    crossinline transform: suspend (T) -> U,
): List<U> =
    myCoroutineScope {
        map {
            myAsync(shouldYield) { transform(it) }
        }
    }

private fun <T> runSuspend(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    while (outcome == null && pending.isNotEmpty()) {
        val next = pending.removeAt(0)
        next.resume(Unit)
    }
    return outcome!!.getOrThrow()
}

private class Packer(private val prefix: String) {
    private fun pack(item: String, tag: String?): String =
        if (tag == null) "$prefix:$item" else "$prefix:$item[$tag]"

    fun packAll(items: List<String>, special: String, shouldYield: Boolean): List<String> =
        runSuspend {
            items.mapConcurrent(shouldYield) { item ->
                if (shouldYield) yieldStep()
                val tag = if (item == special) "S" else null
                pack(item, tag)
            }
        }
}

fun box(): String {
    val packer = Packer("p")
    val expected = listOf("p:a", "p:b[S]", "p:c")
    val immediate = packer.packAll(listOf("a", "b", "c"), "b", shouldYield = false)
    if (immediate != expected) return "Fail immediate: $immediate"
    val suspended = packer.packAll(listOf("a", "b", "c"), "b", shouldYield = true)
    if (suspended != expected) return "Fail suspended: $suspended"
    return "OK"
}
