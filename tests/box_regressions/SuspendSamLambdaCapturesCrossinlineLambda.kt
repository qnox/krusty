// WITH_STDLIB
import kotlin.coroutines.*

fun interface SuspendAction { suspend fun run(v: Long) }

inline fun again(crossinline body: suspend (Long) -> Unit): SuspendAction = SuspendAction { v -> body(v) }

fun first(log: StringBuilder): SuspendAction = again { v -> log.append("a").append(v) }

fun second(log: StringBuilder): SuspendAction = again { v -> log.append("b").append(v) }

fun box(): String {
    val log = StringBuilder()
    suspend {
        first(log).run(1)
        second(log).run(2)
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (log.toString() == "a1b2") "OK" else log.toString()
}
