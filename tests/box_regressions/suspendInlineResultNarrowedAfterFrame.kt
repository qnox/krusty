import kotlin.coroutines.*

class Response(val status: Int)

private suspend fun send(code: Int): Response = Response(code)

private suspend inline fun post(code: Int): Response = send(code)

private suspend inline fun postChecked(code: Int): Response {
    val next = code + 1
    return send(next)
}

private suspend fun use(code: Int): Int {
    val plain = post(code)
    val checked = postChecked(code)
    return plain.status * 10 + checked.status
}

private fun <T> blocking(block: suspend () -> T): T {
    var outcome: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { outcome = it })
    return outcome!!.getOrThrow()
}

fun box(): String {
    val result = blocking { use(1) }
    return if (result == 12) "OK" else "Fail: $result"
}
