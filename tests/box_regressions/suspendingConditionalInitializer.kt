import kotlin.coroutines.*

private var pending: Continuation<Unit>? = null

private suspend fun suspendValue(): Int? {
    suspendCoroutine<Unit> { pending = it }
    return 3
}

private suspend fun selectedValue(suspendBranch: Boolean): Int? {
    val result = if (suspendBranch) suspendValue() else 0
    return result
}

fun box(): String {
    var answer: Result<String>? = null
    suspend {
        when {
            selectedValue(false) != 0 -> "other branch"
            selectedValue(true) != 3 -> "selected branch"
            else -> "OK"
        }
    }.startCoroutine(object : Continuation<String> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<String>) { answer = result }
    })
    val next = pending ?: return "missing suspension"
    pending = null
    next.resume(Unit)
    if (pending != null) return "suspended twice"
    val completed = answer ?: return "missing result"
    return completed.getOrThrow()
}
