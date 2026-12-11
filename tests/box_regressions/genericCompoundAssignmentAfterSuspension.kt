// WITH_STDLIB

import kotlin.coroutines.*

private var pending: Continuation<Unit>? = null
private suspend fun pause() = suspendCoroutine<Unit> { pending = it }

private suspend fun append(values: MutableList<Int>) {
    pause()
    values += 42
}

fun box(): String {
    val values = mutableListOf<Int>()
    var completed = false
    val job = suspend { append(values) }
    job.startCoroutine(object : Continuation<Unit> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) {
            result.getOrThrow()
            completed = true
        }
    })
    if (completed || values.isNotEmpty()) return "completed early"
    val continuation = pending ?: return "missing continuation"
    pending = null
    continuation.resume(Unit)
    return if (completed && values == listOf(42)) "OK" else "unexpected result"
}
