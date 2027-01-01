import kotlin.coroutines.*

var seen = ""

inline suspend fun withText(fn: suspend (String) -> String) = fn("O")
suspend inline fun invokeWith(fn: suspend Int.() -> Unit) { fn(1) }

suspend fun converted(lambda: (String) -> String): String = withText(lambda)

val record: Int.() -> Unit = { seen += "K$this" }

suspend fun convertedReceiver(): String {
    invokeWith(record)
    return seen
}

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = {
        result = converted { it + "K" }
        seen = convertedReceiver()
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "OK" && seen == "K1") "OK" else "$result $seen"
}
