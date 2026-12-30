// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun echo(text: String): String = text

suspend fun lookup(values: Map<String, String>, key: String): String {
    val existing = values[key]
    if (existing != null) return echo(existing)
    return echo("none")
}

fun box(): String {
    var result = ""
    val block: suspend () -> Unit = {
        result = lookup(mapOf("a" to "A"), "a") + lookup(mapOf("a" to "A"), "b")
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (result == "Anone") "OK" else result
}
