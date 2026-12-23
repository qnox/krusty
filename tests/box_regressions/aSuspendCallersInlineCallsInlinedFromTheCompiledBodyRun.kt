// FILE: Declaration.kt
inline fun <R> applied(value: R, block: (R) -> R): R = block(value ?: return value)

inline fun <T> twice(block: () -> T): T {
    block()
    return block()
}
// FILE: Caller.kt
import kotlin.coroutines.*

suspend fun simple(value: String): String = value

suspend fun echo(value: String): String = applied(value) { simple(it) }

suspend fun collect(): String {
    val parts = StringBuilder()
    twice { parts.append(simple("x")) }
    return parts.toString()
}

suspend fun context(): Boolean {
    twice { if (coroutineContext !== EmptyCoroutineContext) return false }
    return true
}

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = ""
    builder { result = echo("O") + collect() + context() }
    var inLambda = ""
    builder { twice { inLambda = if (coroutineContext === EmptyCoroutineContext) "K" else "context" } }
    return if (result == "Oxxtrue") "O" + inLambda else "result $result"
}
