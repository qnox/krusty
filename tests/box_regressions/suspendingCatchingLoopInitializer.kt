import kotlin.coroutines.*

private var pending: Continuation<Unit>? = null

private suspend fun pause() = suspendCoroutine<Unit> { pending = it }

private suspend fun collect(values: List<Int>): List<Int> {
    val collected = mutableListOf<Int>()
    for (item in values) {
        runCatching { pause(); item }.onSuccess { collected.add(it) }
    }
    return collected
}

fun box(): String {
    var answer: Result<String>? = null
    suspend {
        if (collect(listOf(3, 5)) == listOf(3, 5)) "OK" else "unexpected order"
    }.startCoroutine(object : Continuation<String> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<String>) { answer = result }
    })
    repeat(2) {
        val next = pending ?: return "missing suspension"
        pending = null
        next.resume(Unit)
    }
    if (pending != null) return "suspended again"
    val completed = answer ?: return "missing result"
    return completed.getOrThrow()
}
