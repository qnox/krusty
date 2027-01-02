// WITH_STDLIB
import kotlin.coroutines.*

fun interface SuspendAction { suspend fun run(v: Long) }

inline fun again(crossinline body: suspend (Long) -> Unit): SuspendAction = SuspendAction { v -> body(v) }

fun first(log: StringBuilder): SuspendAction = again { v -> log.append("a").append(v) }

fun second(log: StringBuilder): SuspendAction = again { v -> log.append("b").append(v) }

fun interface SuspendSource<T> { suspend fun produce(v: Long): T }

inline fun <T> sourceOf(crossinline body: suspend (Long) -> T): SuspendSource<T> = SuspendSource { v -> body(v) }

fun longs(): SuspendSource<Long> = sourceOf { v -> v * 2 }

fun texts(): SuspendSource<String> = sourceOf { v -> "t$v" }

var resume: Continuation<Int>? = null

suspend fun pause(): Int = suspendCoroutine { resume = it }

fun pausing(): SuspendSource<Int> = sourceOf { v -> pause() + v.toInt() }

fun note(log: StringBuilder, value: Any?) {
    log.append(value)
}

fun box(): String {
    val log = StringBuilder()
    suspend {
        first(log).run(1)
        second(log).run(2)
        note(log, longs().produce(3))
        note(log, texts().produce(4))
        note(log, pausing().produce(5))
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    val suspended = log.toString()
    if (suspended != "a1b26t4") return suspended
    resume!!.resume(10)
    return if (log.toString() == "a1b26t415") "OK" else log.toString()
}
