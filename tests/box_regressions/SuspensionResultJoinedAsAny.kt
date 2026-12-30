// WITH_STDLIB

import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Outcome(val code: Int)

suspend fun execute(code: Int): Outcome = Outcome(code)

suspend fun rebuild(log: StringBuilder) {
    log.append("rebuild ")
}

inline fun <T> guarded(block: () -> T): T = block()

suspend fun refresh(cached: Boolean, log: StringBuilder) {
    guarded {
        if (cached) {
            log.append("touch${execute(3).code} ")
            execute(4)
        } else {
            rebuild(log)
        }
    }
}

fun box(): String {
    val log = StringBuilder()
    val block: suspend () -> Unit = {
        refresh(true, log)
        refresh(false, log)
    }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (log.toString() == "touch3 rebuild ") "OK" else log.toString()
}
