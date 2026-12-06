import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

private var pending: Continuation<String>? = null

private suspend fun waitForText(): String = suspendCoroutineUninterceptedOrReturn { continuation ->
    pending = continuation
    COROUTINE_SUSPENDED
}

private suspend fun size(read: (suspend () -> String)?): Int {
    if (read == null) return 0
    return read().length
}

fun box(): String {
    var result = -1
    val read: suspend () -> Int = { size(::waitForText) + size(null) }
    read.startCoroutine(object : Continuation<Int> {
        override val context = EmptyCoroutineContext

        override fun resumeWith(value: Result<Int>) {
            result = value.getOrThrow()
        }
    })
    if (result != -1) return "completed before resume"
    pending!!.resumeWith(Result.success("OK"))
    return if (result == 2) "OK" else "unexpected result: $result"
}
