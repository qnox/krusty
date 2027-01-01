import kotlin.coroutines.*

var resumeWith: Continuation<Int>? = null

suspend fun next(): Int = suspendCoroutine { resumeWith = it }

class Reader {
    var open = true

    suspend fun drain(): String? {
        try {
            var failure: String? = null
            while (true) {
                when (next()) {
                    1 -> failure = failure ?: "e"
                    2 -> next()
                    else -> return failure
                }
            }
        } catch (e: IllegalStateException) {
            open = false
            throw e
        }
    }
}

fun box(): String {
    var result: String? = "unset"
    suspend { Reader().drain() }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrNull() })
    resumeWith!!.resume(1)
    resumeWith!!.resume(3)
    return if (result == "e") "OK" else "FAIL $result"
}
