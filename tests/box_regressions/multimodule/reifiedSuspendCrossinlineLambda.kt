// A reified suspend inline function whose compiled body constructs a suspend lambda over its
// `crossinline` parameter needs that class specialized for the call. The lambda is placed in the
// regenerated object, not in the caller's frame, so the caller's machine owns none of its
// suspensions.
// MODULE: lib
// FILE: Statement.kt
package lib

class Statement {
    suspend fun <R> execute(block: suspend (Int) -> R): R = block(1)
}

suspend inline fun <reified T, R> Statement.body(crossinline block: suspend (T) -> R): R =
    execute { block(it as T) }

// MODULE: main(lib)
// FILE: ReifiedSuspending.kt
import lib.*
import kotlin.coroutines.*

var log = ""

suspend fun pause(): Unit = suspendCoroutine { it.resume(Unit) }

suspend fun run() {
    Statement().body<Int, Unit> { value -> log += "a$value"; pause(); log += "b" }
}

fun box(): String {
    suspend { run() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (log == "a1b") "OK" else log
}
