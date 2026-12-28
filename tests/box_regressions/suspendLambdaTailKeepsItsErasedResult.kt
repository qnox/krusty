import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

infix fun <T, U : T> T.matches(expected: U?): T = this

fun <T> runLambda(block: suspend () -> T): T {
    var outcome: Any? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it.getOrThrow() })
    @Suppress("UNCHECKED_CAST")
    return outcome as T
}

class Repository {
    suspend fun all(): List<String> = listOf("a", "b")
}

class Probe {
    fun valueTail() = runLambda {
        val result = Repository().all()
        result matches listOf("a", "b")
    }

    fun callTail() = runLambda { Repository().all() matches listOf("a", "b") }

    fun emptyTail() = runLambda {
        val result = Repository().all().filter { it == "none" }
        result matches emptyList()
    }
}

fun box(): String {
    val probe = Probe()
    if (probe.valueTail() != listOf("a", "b")) return "fail value tail"
    if (probe.callTail() != listOf("a", "b")) return "fail call tail"
    if (probe.emptyTail().isNotEmpty()) return "fail empty tail"
    return "OK"
}
