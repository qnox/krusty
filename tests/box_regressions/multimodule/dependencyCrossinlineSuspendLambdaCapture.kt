// MODULE: lib
// FILE: Statement.kt
package lib

class Statement {
    suspend fun execute(block: suspend (Int) -> Unit) {
        block(1)
    }
}

suspend inline fun Statement.wrap(crossinline block: suspend (Int) -> Unit) {
    execute { block(it) }
}

// MODULE: main(lib)
// FILE: Main.kt
import lib.*
import kotlin.coroutines.*

var log = ""

suspend fun pause(): Unit = suspendCoroutine { it.resume(Unit) }

suspend fun run() {
    Statement().wrap { value -> log += "a$value"; pause(); log += "b" }
}

fun box(): String {
    suspend { run() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (log == "a1b") "OK" else log
}
