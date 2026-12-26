import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

var log = ""
var pending: () -> Unit = {}

private fun note(s: String) {
    log += s
}

suspend fun unintercepted(tag: String): Unit = suspendCoroutineUninterceptedOrReturn { c ->
    pending = {
        note(tag)
        c.resume(Unit)
    }
    COROUTINE_SUSPENDED
}

suspend fun intercepted(tag: String): Unit = suspendCoroutine { c ->
    Runnable { note(tag) }.run()
    tag.let { item -> pending = { note(item) } }
    c.resume(Unit)
}

fun start(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    start {
        unintercepted("a")
        intercepted("b")
    }
    pending()
    pending()
    return if (log == "abb") "OK" else "fail: $log"
}
