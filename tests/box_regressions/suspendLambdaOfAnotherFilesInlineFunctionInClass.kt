// WITH_STDLIB
// A suspend lambda written in another file's inline function is a class, also for a caller
// that inlines the function inside a class of its own.
// FILE: helpers.kt
import kotlin.coroutines.*

suspend fun <T> withValue(value: String, block: suspend (String) -> T): T = block(value)

internal suspend inline fun traced(entries: List<String>, crossinline block: suspend () -> Unit) {
    withValue(entries.first()) {
        try {
            block()
        } finally {
            entries.size
        }
    }
}

inline fun deferred(prefix: String, crossinline block: () -> String): suspend () -> String {
    val body: suspend () -> String = { prefix + block() }
    return body
}

fun run(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

// FILE: main.kt
internal class Provider(private val entries: List<String>) {
    suspend fun trace(block: suspend () -> Unit) {
        traced(entries, block)
    }

    fun build(): suspend () -> String = deferred("K") { "!" }
}

fun box(): String {
    var result = ""
    run {
        val provider = Provider(listOf("entry"))
        provider.trace { result += "O" }
        result += provider.build()()
    }
    return if (result == "OK!") "OK" else result
}
