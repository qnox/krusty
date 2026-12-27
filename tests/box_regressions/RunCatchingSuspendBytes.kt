import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

sealed class Outcome {
    class Success : Outcome()
    class Failed(val message: String) : Outcome()
}

suspend fun work(s: String) {
    if (s.isEmpty()) throw IllegalStateException("empty")
}

class Runner {
    suspend fun run(s: String): Outcome = runCatching { work(s) }.fold(
        onSuccess = { Outcome.Success() },
        onFailure = { e -> Outcome.Failed(e.message ?: e.toString()) },
    )
}

fun box(): String {
    var success: Outcome? = null
    var failure: Outcome? = null
    suspend {
        success = Runner().run("a")
        failure = Runner().run("")
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (success !is Outcome.Success) return "fail suspend success"
    val failed = failure
    if (failed !is Outcome.Failed || failed.message != "empty") return "fail suspend failure"
    return "OK"
}
