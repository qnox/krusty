import kotlin.coroutines.*

suspend fun current(): String = suspendCoroutine { it.resume("c") }

fun String.record(log: StringBuilder) {
    log.append(this)
}

fun box(): String {
    val log = StringBuilder()
    suspend {
        for (i in 1..2) {
            Result.failure<Int>(IllegalStateException()).onFailure { current().record(log) }
        }
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (log.toString() == "cc") "OK" else "FAIL $log"
}
