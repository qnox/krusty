import kotlin.coroutines.*

var pending: Continuation<Unit>? = null

suspend fun pause() = suspendCoroutine<Unit> { pending = it }

suspend fun load(value: String): String {
    pause()
    return value
}

suspend fun statementPosition(f: suspend () -> String) {
    f().length
}

suspend fun valuePosition(f: suspend () -> String): Int = f().length + load("xy").length

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    var result = -1
    builder {
        statementPosition { load("abc") }
        result = valuePosition { load("de") }
    }
    pending?.resume(Unit)
    pending?.resume(Unit)
    pending?.resume(Unit)
    return if (result == 4) "OK" else "fail $result"
}
