// WITH_STDLIB
import kotlin.coroutines.*

inline suspend fun runS(fn: suspend (String) -> String) = fn("O")

suspend fun convertedParameter(lambda: (String) -> String): String = runS(lambda)

suspend fun convertedLocal(): String {
    val lambda: (String) -> String = { it + "K" }
    return runS(lambda)
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder {
        result = convertedParameter { it + "1" } + convertedLocal()
    }
    return if (result == "O1OK") "OK" else "Fail: $result"
}
