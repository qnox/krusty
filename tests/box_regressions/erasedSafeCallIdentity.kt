import kotlin.coroutines.*

inline fun <T> T.observe(original: Any?, consume: (Boolean) -> Boolean): Boolean =
    consume(this === original)

fun plain(value: Int?): Boolean {
    val original: Any? = value
    return value?.observe(original) { it } ?: false
}

suspend fun suspended(value: Int?): Boolean {
    val original: Any? = value
    return value?.observe(original) { it } ?: false
}

suspend fun runSuspended(): String =
    "${suspended(1000)},${suspended(null)}"

fun box(): String {
    val plainResult = "${plain(1000)},${plain(null)}"
    if (plainResult != "true,false") return "plain=$plainResult"
    var suspendedResult = "incomplete"
    val work: suspend () -> String = { runSuspended() }
    work.startCoroutine(Continuation(EmptyCoroutineContext) { suspendedResult = it.getOrThrow() })
    return if (suspendedResult == "true,false") "OK" else "suspended=$suspendedResult"
}
