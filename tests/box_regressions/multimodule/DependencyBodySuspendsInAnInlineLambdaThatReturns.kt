// MODULE: lib
// FILE: Lib.kt
package lib

class Resp {
    var closed = ""
    suspend fun cleanup(cause: Throwable?) {
        closed += if (cause == null) "c" else "x"
    }
    suspend fun text(): String = "body"
}

private inline fun <T> unwrap(block: () -> T): T {
    try {
        return block()
    } catch (cause: IllegalStateException) {
        throw RuntimeException("wrapped", cause)
    }
}

class Statement {
    private suspend fun fetch(): Resp = Resp()

    suspend fun <T> execute(block: suspend (Resp) -> T): T = unwrap {
        val response = fetch()
        try {
            val result = block(response)
            response.cleanup(null)
            return result
        } catch (cause: Throwable) {
            response.cleanup(cause)
            throw cause
        }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import kotlin.coroutines.*
import lib.*

fun box(): String {
    var result = "none"
    val body: suspend () -> Unit = {
        result = Statement().execute { it.text() }
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "body") "OK" else "FAIL: $result"
}
