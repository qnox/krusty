import kotlin.coroutines.*

class Done : Continuation<Unit> {
    override val context: CoroutineContext = EmptyCoroutineContext
    override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
}

var parked: Continuation<Int>? = null
var log = ""
suspend fun step(): Int = suspendCoroutine { parked = it }

suspend fun cancelled(): Int {
    try {
        try {
            try {
                return 1
            } finally {
                throw IllegalStateException()
            }
        } catch (e: IllegalStateException) {
            log += "c"
        }
    } finally {
        step()
        log += "f"
    }
    return 2
}

fun box(): String {
    var r = 0
    suspend { r = cancelled() }.startCoroutine(Done())
    parked!!.resume(0)
    return if (r == 2 && log == "cf") "OK" else "F:$r:$log"
}
