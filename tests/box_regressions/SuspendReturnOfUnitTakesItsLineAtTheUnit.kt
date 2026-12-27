// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun pause() {}

suspend fun record(log: StringBuilder, text: String) {
    pause()
    if (text.length > 1) {
        log.append("long ")
        return
    }
    pause()
    log.append("short ")
}

suspend fun skip(log: StringBuilder, text: String) {
    if (text.isEmpty()) {
        return
    }
    log.append(text)
}

fun box(): String {
    val log = StringBuilder()
    val block: suspend () -> Unit = {
        record(log, "ab")
        record(log, "c")
        skip(log, "")
        skip(log, "d")
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (log.toString() == "long short d") "OK" else log.toString()
}
